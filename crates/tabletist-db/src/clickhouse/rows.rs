//! A table's rows, by page, and how many there are.
//!
//! Nothing a person typed is in a statement: a filter's value is bound
//! ([`Params`]), and a column is named only where the server's own list of
//! the table's columns has it. ClickHouse makes another value of one that
//! does not fit the type it is cast to (300 is the `UInt8` 44, the 30th of
//! February is the 2nd of March), which would find rows nobody asked for:
//! so a value is checked against the column's type here, and one that does
//! not fit is refused before anything of the page is sent.

use std::net::IpAddr;

use chrono::{Datelike, NaiveDate, NaiveTime};

use super::catalog::{Asked, UNKNOWN_TABLE, cells, identifier, quiet, refused, text};
use super::http::{MAX_PARAMS, TOO_LONG};
use super::types::{bare, family};
use super::{ROWS, Session};
use crate::dialect::{escape_like, in_values};
use crate::{
    Dialect, Error, Filter, FilterOp, MAX_COLUMNS_LISTED, ObjectRef, Result, RowPage, RowQuery,
    SortDir, Value,
};

const DIALECT: Dialect = Dialect::ClickHouse;

/// The values of a statement, `{p1:String}` the first. Each goes in the
/// request's body, beside the statement and not in it.
#[derive(Debug, Default)]
struct Params(Vec<String>);

impl Params {
    /// What stands for `value` in the statement.
    fn bind(&mut self, value: impl Into<String>) -> String {
        self.0.push(value.into());
        format!("{{p{}:String}}", self.0.len())
    }
}

/// A table's columns that can be read, and the start of its sorting key.
struct Shape {
    /// Each column's name and type.
    columns: Vec<(String, String)>,
    key: Vec<String>,
}

impl Shape {
    /// The type of the column `name`, which is then safe to name.
    fn type_of(&self, name: &str) -> Result<&str> {
        self.columns
            .iter()
            .find_map(|(column, type_name)| (column == name).then_some(type_name.as_str()))
            .ok_or_else(|| {
                Error::query("the table has no such column, or does not show it to this user")
            })
    }
}

/// One page of `query`'s rows. A table's rows have no key, so a page is
/// never said to be in the order of one: rows that are equal in what they
/// are sorted by may change places between two pages.
pub(super) async fn page(session: &Session, query: &RowQuery) -> Result<RowPage> {
    no_raw_where(query)?;
    let shape = shape(session, &query.object, Asked::Rows).await?;
    let mut params = Params::default();
    let sql = select(query, &shape, &mut params)?;
    // One row more than the page, and the answer is read to its end: the
    // statement is then over, and nothing is left to stop.
    let most = query.limit.saturating_add(1);
    let mut page = session
        .run(|_| sql, &params.0, most, SETTINGS)
        .await
        .map_err(|error| quiet(error, Asked::Rows))?;
    page.has_more = page.rows.len() > query.limit as usize;
    page.rows.truncate(query.limit as usize);
    Ok(page)
}

/// How many rows `query` keeps, counted no further than `most`.
pub(super) async fn count(session: &Session, query: &RowQuery, most: Option<u64>) -> Result<u64> {
    no_raw_where(query)?;
    let shape = match query.filters.as_slice() {
        [] => Shape {
            columns: Vec::new(),
            key: Vec::new(),
        },
        _ => shape(session, &query.object, Asked::Count).await?,
    };
    let mut params = Params::default();
    let table = identifier(&query.object);
    let kept = conditions(query, &shape, &mut params)?;
    let sql = match most {
        None => format!("SELECT count() FROM {table}{kept}"),
        Some(most) => {
            format!("SELECT count() FROM (SELECT 1 FROM {table}{kept} LIMIT {most})")
        }
    };
    let page = session
        .run(|_| sql, &params.0, 1, SETTINGS)
        .await
        .map_err(|error| quiet(error, Asked::Count))?;
    let counted = match page.rows.as_slice() {
        [row] => match row.as_slice() {
            [Value::Int(rows)] => u64::try_from(*rows).ok(),
            [Value::Text(rows)] => rows.parse().ok(),
            _ => None,
        },
        _ => None,
    };
    counted.ok_or_else(|| refused(None, Asked::Count))
}

/// [`ROWS`], and that `*` is the columns a table stores, whatever the
/// user's profile says.
const SETTINGS: &[(&str, &str)] = &{
    let mut settings = [("", ""); ROWS.len() + 2];
    let mut at = 0;
    while at < ROWS.len() {
        settings[at] = ROWS[at];
        at += 1;
    }
    settings[at] = ("asterisk_include_materialized_columns", "0");
    settings[at + 1] = ("asterisk_include_alias_columns", "0");
    settings
};

/// A condition typed as SQL could call what reads a file or another
/// server, which `readonly` does not stop: none is sent until something
/// checks it.
fn no_raw_where(query: &RowQuery) -> Result<()> {
    match query.raw_where.as_deref().map(str::trim) {
        None | Some("") => Ok(()),
        Some(_) => Err(Error::Unsupported(
            "a condition written in SQL is not run on ClickHouse yet; use the filters",
        )),
    }
}

async fn shape(session: &Session, object: &ObjectRef, asked: Asked) -> Result<Shape> {
    let mut params = Params::default();
    let schema = params.bind(&object.schema);
    let name = params.bind(&object.name);
    // The table's own row has its sorting key, which is thus sent once and
    // not beside each column. Nothing is given a name here: one that is a
    // column's would stand for it in the `WHERE`. An `EPHEMERAL` column is never stored, and no
    // statement reads one.
    let sql = format!(
        "SELECT 0, sorting_key, '', 0 \
         FROM system.tables WHERE database = {schema} AND name = {name} \
         UNION ALL SELECT 1, name, type, is_in_sorting_key \
         FROM system.columns WHERE database = {schema} AND table = {name} \
         AND default_kind != 'EPHEMERAL'"
    );
    let page = session
        .run(|_| sql, &params.0, MAX_COLUMNS_LISTED + 1, ROWS)
        .await
        .map_err(|error| quiet(error, asked))?;
    if page.has_more {
        return Err(Error::query(format!(
            "the table has more than the {MAX_COLUMNS_LISTED} columns Tabletist reads"
        )));
    }
    let mut columns = Vec::with_capacity(page.rows.len());
    let mut in_key = Vec::new();
    let mut sorting = None;
    for row in &page.rows {
        let [is_column, name, type_name, is_in_key] = cells(row)?;
        // A name that is no text cannot be asked for, and a key that holds
        // one orders nothing.
        let name = text(name);
        if *is_column == Value::Int(0) {
            sorting = Some(name.unwrap_or_default());
            continue;
        }
        let Ok(name) = name else { continue };
        if *is_in_key == Value::Int(1) {
            in_key.push(name.clone());
        }
        columns.push((name, text(type_name)?));
    }
    let Some(sorting) = sorting else {
        return Err(refused(Some(UNKNOWN_TABLE), asked));
    };
    Ok(Shape {
        columns,
        key: plain_key(&sorting, &in_key),
    })
}

/// The columns a sorting key starts with, up to its first expression. The
/// key's own text goes into no statement: each of its parts must be the
/// name of a column the server says is in the key, as the server writes
/// names. Rows in the order of the key's start come as cheaply as in that
/// of all of it.
fn plain_key(sorting: &str, in_key: &[String]) -> Vec<String> {
    let mut key = Vec::new();
    let mut rest = sorting;
    while let Some((column, after)) = in_key.iter().find_map(|column| {
        // The rest must end there or go on with another part: `id` is no
        // start of `id + 1`, nor of `id DESC`.
        let quoted = DIALECT.quote_ident(column);
        let bare = is_word(column).then_some(column.as_str());
        [Some(quoted.as_str()), bare]
            .into_iter()
            .flatten()
            .find_map(|name| {
                let after = rest.strip_prefix(name)?;
                (after.is_empty() || after.starts_with(", ")).then_some((column, after))
            })
    }) {
        key.push(column.clone());
        match after.strip_prefix(", ") {
            Some(after) => rest = after,
            None => break,
        }
    }
    key
}

fn is_word(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn select(query: &RowQuery, shape: &Shape, params: &mut Params) -> Result<String> {
    let mut sql = format!("SELECT * FROM {}", identifier(&query.object));
    sql.push_str(&conditions(query, shape, params)?);
    let mut order: Vec<String> = Vec::new();
    for sort in &query.sort {
        shape.type_of(&sort.column)?;
        let dir = match sort.dir {
            SortDir::Asc => "ASC",
            SortDir::Desc => "DESC",
        };
        order.push(format!("{} {dir}", DIALECT.quote_ident(&sort.column)));
    }
    for column in &shape.key {
        if !query.sort.iter().any(|sort| &sort.column == column) {
            order.push(format!("{} ASC", DIALECT.quote_ident(column)));
        }
    }
    if !order.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(&order.join(", "));
    }
    sql.push_str(&format!(
        " LIMIT {} OFFSET {}",
        u64::from(query.limit) + 1,
        query.offset
    ));
    Ok(sql)
}

fn conditions(query: &RowQuery, shape: &Shape, params: &mut Params) -> Result<String> {
    let mut conditions = Vec::with_capacity(query.filters.len());
    for filter in &query.filters {
        let type_name = shape.type_of(&filter.column)?;
        conditions.push(condition(filter, type_name, params)?);
    }
    Ok(match conditions.as_slice() {
        [] => String::new(),
        _ => format!(" WHERE {}", conditions.join(" AND ")),
    })
}

fn condition(filter: &Filter, type_name: &str, params: &mut Params) -> Result<String> {
    let column = DIALECT.quote_ident(&filter.column);
    let compared = Compared::of(type_name);
    let unfit = |expects: &str| Error::query(format!("{}: {expects}", filter.column));
    if compared == Compared::Nothing && filter.op.takes_value() {
        return Err(unfit(
            "holds an aggregate function's state, which equals no value typed here",
        ));
    }
    let as_text = format!("toString({column})");
    // A type with no order or no value of its own here is compared as the
    // text it is shown as.
    let left = match &compared {
        Compared::Shown => &as_text,
        _ => &column,
    };
    let ordered = |op: &str, params: &mut Params| -> Result<String> {
        let left = match &compared {
            Compared::Shown => {
                return Err(unfit("has no order to compare by; use = or contains"));
            }
            // By label, as it is shown, and not by the number behind it.
            Compared::Enum => &as_text,
            _ => &column,
        };
        let value = compared
            .operand(&filter.value, params)
            .map_err(|why| unfit(&why))?;
        Ok(format!("{left} {op} {value}"))
    };
    // `is` whether the column is to be one of the values, or none of them.
    let among = |is: bool, values: &[&str], params: &mut Params| -> Result<String> {
        let mut operands = Vec::with_capacity(values.len());
        for value in values {
            operands.push(compared.operand(value, params).map_err(|why| unfit(&why))?);
        }
        // `IN` takes no value of a wider type, as a moment may be here.
        let one_by_one = operands.len() == 1 || matches!(compared, Compared::DateTime(_));
        Ok(if one_by_one {
            let (equals, joined) = if is { ("=", " OR ") } else { ("<>", " AND ") };
            let compared: Vec<_> = operands
                .iter()
                .map(|operand| format!("{left} {equals} {operand}"))
                .collect();
            match compared.as_slice() {
                [alone] => alone.clone(),
                _ => format!("({})", compared.join(joined)),
            }
        } else {
            let not = if is { "" } else { "NOT " };
            format!("{left} {not}IN ({})", operands.join(", "))
        })
    };
    Ok(match filter.op {
        FilterOp::Eq => among(true, &[&filter.value], params)?,
        FilterOp::Ne => among(false, &[&filter.value], params)?,
        FilterOp::In => match in_values(&filter.value)
            .take(MAX_PARAMS + 1)
            .collect::<Vec<_>>()
            .as_slice()
        {
            [] => "1 = 0".to_owned(),
            values if values.len() > MAX_PARAMS => return Err(Error::query(TOO_LONG)),
            values => among(true, values, params)?,
        },
        FilterOp::Lt => ordered("<", params)?,
        FilterOp::Gt => ordered(">", params)?,
        FilterOp::Le => ordered("<=", params)?,
        FilterOp::Ge => ordered(">=", params)?,
        FilterOp::IsNull => format!("{column} IS NULL"),
        FilterOp::IsNotNull => format!("{column} IS NOT NULL"),
        FilterOp::Contains => {
            let pattern = params.bind(format!("%{}%", escape_like(&filter.value)));
            format!("{as_text} ILIKE {pattern}")
        }
        FilterOp::StartsWith => {
            let pattern = params.bind(format!("{}%", escape_like(&filter.value)));
            format!("{as_text} ILIKE {pattern}")
        }
    })
}

/// How a column's values are compared with one that was typed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Compared {
    Text,
    Enum,
    Integer(&'static Integer),
    Decimal {
        precision: usize,
        scale: usize,
    },
    Float32,
    Float64,
    Bool,
    Date,
    Date32,
    /// With its zone, `None` for the server's.
    DateTime(Option<String>),
    DateTime64(usize, Option<String>),
    Uuid,
    Ip(&'static str),
    /// By the text it is shown as: `Array`, `Map`, `JSON`, `Dynamic`, an
    /// interval, a type that is not known here.
    Shown,
    Nothing,
}

/// An integer type, with the digits of its least and its greatest value.
#[derive(Debug, PartialEq, Eq)]
struct Integer {
    name: &'static str,
    least: &'static str,
    most: &'static str,
}

static INTEGERS: [Integer; 12] = {
    const fn of(name: &'static str, least: &'static str, most: &'static str) -> Integer {
        Integer { name, least, most }
    }
    [
        of("Int8", "128", "127"),
        of("Int16", "32768", "32767"),
        of("Int32", "2147483648", "2147483647"),
        of("Int64", "9223372036854775808", "9223372036854775807"),
        of(
            "Int128",
            "170141183460469231731687303715884105728",
            "170141183460469231731687303715884105727",
        ),
        of(
            "Int256",
            "57896044618658097711785492504343953926634992332820282019728792003956564819968",
            "57896044618658097711785492504343953926634992332820282019728792003956564819967",
        ),
        of("UInt8", "0", "255"),
        of("UInt16", "0", "65535"),
        of("UInt32", "0", "4294967295"),
        of("UInt64", "0", "18446744073709551615"),
        of("UInt128", "0", "340282366920938463463374607431768211455"),
        of(
            "UInt256",
            "0",
            "115792089237316195423570985008687907853269984665640564039457584007913129639935",
        ),
    ]
};

impl Compared {
    /// By the type's name. What of it goes into a statement is written
    /// here again from what was read, never copied.
    fn of(type_name: &str) -> Self {
        let arguments = || arguments(bare(type_name));
        match family(type_name) {
            "String" | "FixedString" => Self::Text,
            "Enum8" | "Enum16" => Self::Enum,
            "Float32" => Self::Float32,
            "Float64" => Self::Float64,
            "Bool" => Self::Bool,
            "Date" => Self::Date,
            "Date32" => Self::Date32,
            "DateTime" => match arguments().as_slice() {
                [] => Self::DateTime(None),
                [at] => match zone(at) {
                    Some(zone) => Self::DateTime(Some(zone)),
                    None => Self::Shown,
                },
                _ => Self::Shown,
            },
            "DateTime64" => {
                let arguments = arguments();
                let scale = arguments
                    .first()
                    .and_then(|scale| scale.parse().ok())
                    .filter(|scale| *scale <= 9);
                match (scale, &arguments[1.min(arguments.len())..]) {
                    (Some(scale), []) => Self::DateTime64(scale, None),
                    (Some(scale), [at]) => match zone(at) {
                        Some(zone) => Self::DateTime64(scale, Some(zone)),
                        None => Self::Shown,
                    },
                    _ => Self::Shown,
                }
            }
            "Decimal" => match arguments()
                .iter()
                .map(|argument| argument.parse().ok())
                .collect::<Vec<Option<usize>>>()
                .as_slice()
            {
                [Some(precision), Some(scale)] if scale <= precision && *precision <= 76 => {
                    Self::Decimal {
                        precision: *precision,
                        scale: *scale,
                    }
                }
                _ => Self::Shown,
            },
            "UUID" => Self::Uuid,
            "IPv4" => Self::Ip("IPv4"),
            "IPv6" => Self::Ip("IPv6"),
            "AggregateFunction" => Self::Nothing,
            name => match INTEGERS.iter().find(|integer| integer.name == name) {
                Some(integer) => Self::Integer(integer),
                None => Self::Shown,
            },
        }
    }

    /// `value` as what the column is compared with, or what the column
    /// takes where it is none of its values.
    fn operand(&self, value: &str, params: &mut Params) -> std::result::Result<String, String> {
        // A text's spaces are its own; no other type's value has any.
        let typed = value.trim();
        let cast = |value: &str, to: &str, params: &mut Params| {
            format!("CAST({} AS {to})", params.bind(value))
        };
        Ok(match self {
            Self::Text | Self::Enum | Self::Shown | Self::Nothing => params.bind(value),
            Self::Integer(integer) => {
                let (negative, digits, "") = number(typed)
                    .ok_or_else(|| format!("{} takes a whole number", integer.name))?
                else {
                    return Err(format!("{} takes a whole number", integer.name));
                };
                let bound = if negative {
                    integer.least
                } else {
                    integer.most
                };
                if (digits.len(), digits) > (bound.len(), bound) {
                    return Err(format!("the number is outside {}'s range", integer.name));
                }
                let sign = if negative && digits != "0" { "-" } else { "" };
                cast(&format!("{sign}{digits}"), integer.name, params)
            }
            Self::Decimal { precision, scale } => {
                let (negative, whole, fraction) =
                    number(typed).ok_or("takes a number, written with no exponent")?;
                if fraction.len() > *scale {
                    return Err(format!("holds at most {scale} digits after the point"));
                }
                if whole != "0" && whole.len() > precision - scale {
                    return Err(format!(
                        "holds at most {} digits before the point",
                        precision - scale
                    ));
                }
                let sign = if negative { "-" } else { "" };
                let point = if fraction.is_empty() { "" } else { "." };
                cast(
                    &format!("{sign}{whole}{point}{fraction}"),
                    &format!("Decimal({precision}, {scale})"),
                    params,
                )
            }
            Self::Float32 | Self::Float64 => {
                let number: f64 = typed.parse().map_err(|_| "takes a number")?;
                let (name, too_large) = match self {
                    Self::Float32 => ("Float32", (number as f32).is_infinite()),
                    _ => ("Float64", number.is_infinite()),
                };
                let word = typed.trim_start_matches(['+', '-']);
                if too_large && word.starts_with(|first: char| !first.is_ascii_alphabetic()) {
                    return Err(format!("the number is outside {name}'s range"));
                }
                // Written again: the words the two read for what no digits
                // write are not all the same.
                let written = if number.is_finite() {
                    typed.trim_start_matches('+').to_owned()
                } else if number.is_nan() {
                    "nan".to_owned()
                } else if number.is_sign_positive() {
                    "inf".to_owned()
                } else {
                    "-inf".to_owned()
                };
                cast(&written, name, params)
            }
            Self::Bool => match typed.to_ascii_lowercase().as_str() {
                "true" | "1" => cast("true", "Bool", params),
                "false" | "0" => cast("false", "Bool", params),
                _ => return Err("takes true or false".into()),
            },
            Self::Date | Self::Date32 => {
                let moment = Moment::read(typed)
                    .filter(|moment| moment.time.is_none())
                    .ok_or("takes a date, as 2026-01-31")?;
                let year = moment.date.year();
                // `Date` ends in 2149: a day past it is compared as the
                // wider type, which has it. One of its own keeps the
                // server's use of an index.
                let to = match self {
                    Self::Date if (1970..2149).contains(&year) => "Date",
                    _ if (1900..2300).contains(&year) => "Date32",
                    _ => return Err("takes a date from 1900 to 2299".into()),
                };
                cast(&moment.written(0), to, params)
            }
            Self::DateTime(zone) | Self::DateTime64(_, zone) => {
                let moment =
                    Moment::read(typed).ok_or("takes a date and a time, as 2026-01-31 12:30:00")?;
                let zoned = |lead: &str| match zone {
                    Some(zone) => format!("{lead}'{zone}'"),
                    None => String::new(),
                };
                let year = moment.date.year();
                let scale = match self {
                    Self::DateTime64(scale, _) => (*scale).max(moment.fraction.len()),
                    _ => moment.fraction.len(),
                };
                let to = match self {
                    // Well inside what 32 bits of seconds hold, in any zone.
                    Self::DateTime(Some(_)) if scale == 0 && (1971..2106).contains(&year) => {
                        format!("DateTime({})", zoned(""))
                    }
                    Self::DateTime(None) if scale == 0 && (1971..2106).contains(&year) => {
                        "DateTime".to_owned()
                    }
                    // Nanoseconds fill 64 bits in 2262.
                    _ if (1900..if scale == 9 { 2262 } else { 2300 }).contains(&year) => {
                        format!("DateTime64({scale}{})", zoned(", "))
                    }
                    _ => {
                        return Err(
                            "takes a year from 1900 to 2299 (2261 to the nanosecond)".into()
                        );
                    }
                };
                cast(&moment.written(scale), &to, params)
            }
            Self::Uuid => {
                let is_uuid = typed.len() == 36
                    && typed.bytes().enumerate().all(|(at, byte)| match at {
                        8 | 13 | 18 | 23 => byte == b'-',
                        _ => byte.is_ascii_hexdigit(),
                    });
                if !is_uuid {
                    return Err("takes a UUID".into());
                }
                cast(typed, "UUID", params)
            }
            Self::Ip(name) => match (*name, typed.parse()) {
                ("IPv4", Ok(IpAddr::V4(address))) => cast(&address.to_string(), name, params),
                ("IPv6", Ok(IpAddr::V6(address))) => cast(&address.to_string(), name, params),
                ("IPv6", Ok(IpAddr::V4(address))) => {
                    cast(&address.to_ipv6_mapped().to_string(), name, params)
                }
                _ => return Err(format!("takes an {name} address")),
            },
        })
    }
}

/// A type's arguments, cut at its commas: for the types whose own hold
/// none (a number, a zone). A zone that did would be refused by [`zone`].
fn arguments(bare: &str) -> Vec<&str> {
    bare.split_once('(')
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .map(|inner| inner.split(',').map(str::trim).collect())
        .unwrap_or_default()
}

/// A zone's name out of its quotes, where it is one: `Asia/Tokyo`,
/// `Etc/GMT+3`.
fn zone(argument: &str) -> Option<String> {
    let name = argument.strip_prefix('\'')?.strip_suffix('\'')?;
    let is_name = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_' | b'+' | b'-'));
    is_name.then(|| name.to_owned())
}

/// A number of digits alone: its sign, its whole digits with no zero
/// before them, and its fraction's with none after. An exponent is none.
fn number(typed: &str) -> Option<(bool, &str, &str)> {
    let (negative, digits) = match typed.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, typed.strip_prefix('+').unwrap_or(typed)),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let are_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    if whole.len() + fraction.len() == 0 || !are_digits(whole) || !are_digits(fraction) {
        return None;
    }
    let whole = match whole.trim_start_matches('0') {
        "" => "0",
        whole => whole,
    };
    Some((negative, whole, fraction.trim_end_matches('0')))
}

/// A day of the calendar, and a time of it where one was typed.
struct Moment {
    date: NaiveDate,
    time: Option<NaiveTime>,
    /// The digits of a second's fraction, with no zero after them.
    fraction: String,
}

impl Moment {
    /// `2026-01-31`, `2026-01-31 12:30`, with seconds, and with up to nine
    /// digits of a fraction. A `T` may stand for the space.
    fn read(typed: &str) -> Option<Self> {
        let (date, time) = match typed.split_once([' ', 'T']) {
            Some((date, time)) => (date, Some(time)),
            None => (typed, None),
        };
        // chrono takes `2026-1-5` and a signed year too.
        let of_form = |text: &str, form: &str| {
            text.len() == form.len()
                && text
                    .bytes()
                    .zip(form.bytes())
                    .all(|(byte, form)| match form {
                        b'0' => byte.is_ascii_digit(),
                        mark => byte == mark,
                    })
        };
        if !of_form(date, "0000-00-00") {
            return None;
        }
        let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
        let Some(time) = time else {
            return Some(Self {
                date,
                time: None,
                fraction: String::new(),
            });
        };
        let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
        let of_digits = fraction.bytes().all(|byte| byte.is_ascii_digit());
        if fraction.len() > 9 || !of_digits || (time.contains('.') && fraction.is_empty()) {
            return None;
        }
        let clock = if of_form(clock, "00:00") && fraction.is_empty() {
            format!("{clock}:00")
        } else if of_form(clock, "00:00:00") && !clock.ends_with(":60") {
            clock.to_owned()
        } else {
            return None;
        };
        Some(Self {
            date,
            time: Some(NaiveTime::parse_from_str(&clock, "%H:%M:%S").ok()?),
            fraction: fraction.trim_end_matches('0').to_owned(),
        })
    }

    /// As the server reads it: a date alone where no time was typed and
    /// `scale` asks for no fraction of one.
    fn written(&self, scale: usize) -> String {
        let mut text = self.date.format("%Y-%m-%d").to_string();
        if self.time.is_some() || scale > 0 {
            let time = self.time.unwrap_or_default();
            text.push_str(&time.format(" %H:%M:%S").to_string());
        }
        if scale > 0 {
            text.push_str(&format!(".{:0<scale$}", self.fraction));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sort;

    fn shape() -> Shape {
        let columns = [
            ("id", "UInt64"),
            ("small", "Nullable(UInt8)"),
            ("big", "Int256"),
            ("title", "LowCardinality(Nullable(String))"),
            ("price", "Decimal(9, 2)"),
            ("ratio", "Float32"),
            ("open", "Bool"),
            ("day", "Date"),
            ("at", "DateTime('Asia/Tokyo')"),
            ("here", "DateTime"),
            ("fine", "DateTime64(3, 'UTC')"),
            ("key", "UUID"),
            ("from", "IPv4"),
            ("kind", "Enum8('a' = 1)"),
            ("tags", "Array(String)"),
            ("state", "AggregateFunction(sum, UInt64)"),
            ("total", "SimpleAggregateFunction(sum, UInt64)"),
            ("odd", "DateTime('a\\') OR 1')"),
            ("a` OR 1 -- ", "String"),
        ];
        Shape {
            columns: columns
                .map(|(name, kind)| (name.into(), kind.into()))
                .into(),
            key: vec!["id".into(), "day".into()],
        }
    }

    fn filter(column: &str, op: FilterOp, value: &str) -> Filter {
        Filter {
            column: column.into(),
            op,
            value: value.into(),
        }
    }

    fn written(column: &str, op: FilterOp, value: &str) -> Result<(String, Vec<String>)> {
        let shape = shape();
        let filter = filter(column, op, value);
        let mut params = Params::default();
        let sql = condition(&filter, shape.type_of(column)?, &mut params)?;
        Ok((sql, params.0))
    }

    #[test]
    fn a_page_names_columns_and_binds_values() {
        let mut query = RowQuery::new(ObjectRef::new("shop`", r"bo\oks"), 100);
        query.offset = 200;
        query.filters = vec![
            filter("title", FilterOp::Contains, r"50%_\ 'x"),
            filter("small", FilterOp::In, "1, 2,,"),
            filter("a` OR 1 -- ", FilterOp::Ne, "' OR 1 --"),
            filter("title", FilterOp::IsNull, ""),
        ];
        query.sort = vec![
            Sort {
                column: "price".into(),
                dir: SortDir::Desc,
            },
            Sort {
                column: "day".into(),
                dir: SortDir::Asc,
            },
        ];
        let mut params = Params::default();
        let sql = select(&query, &shape(), &mut params).unwrap();
        assert_eq!(
            sql,
            r"SELECT * FROM `shop\``.`bo\\oks` WHERE toString(`title`) ILIKE {p1:String} AND \
`small` IN (CAST({p2:String} AS UInt8), CAST({p3:String} AS UInt8)) AND \
`a\` OR 1 -- ` <> {p4:String} AND `title` IS NULL \
ORDER BY `price` DESC, `day` ASC, `id` ASC LIMIT 101 OFFSET 200"
                .replace("\\\n", "")
        );
        assert_eq!(params.0, [r"%50\%\_\\ 'x%", "1", "2", "' OR 1 --"]);

        query.limit = u32::MAX;
        query.filters = vec![filter("nowhere", FilterOp::IsNull, "")];
        assert!(select(&query, &shape(), &mut params).is_err());
        query.filters.clear();
        query.sort[0].column = "nowhere".into();
        assert!(select(&query, &shape(), &mut params).is_err());
        query.sort.clear();
        let sql = select(&query, &shape(), &mut params).unwrap();
        assert!(sql.ends_with("`id` ASC, `day` ASC LIMIT 4294967296 OFFSET 200"));
    }

    /// The server makes another value of one that does not fit, so each
    /// reaches it as one that does.
    #[test]
    fn a_value_is_bound_as_its_columns_type_has_it() {
        for (column, typed, to, bound) in [
            (
                "id",
                "18446744073709551615",
                "UInt64",
                "18446744073709551615",
            ),
            ("small", " +007.0 ", "UInt8", "7"),
            ("total", "3", "UInt64", "3"),
            (
                "big",
                "-57896044618658097711785492504343953926634992332820282019728792003956564819968",
                "Int256",
                "-57896044618658097711785492504343953926634992332820282019728792003956564819968",
            ),
            ("price", "-01.5", "Decimal(9, 2)", "-1.5"),
            ("price", ".50", "Decimal(9, 2)", "0.5"),
            ("ratio", "1e5", "Float32", "1e5"),
            ("ratio", "-Infinity", "Float32", "-inf"),
            ("open", "TRUE", "Bool", "true"),
            ("day", "2024-02-29", "Date", "2024-02-29"),
            ("day", "2200-01-01", "Date32", "2200-01-01"),
            (
                "at",
                "2026-01-02T03:04",
                "DateTime('Asia/Tokyo')",
                "2026-01-02 03:04:00",
            ),
            ("here", "2026-01-02", "DateTime", "2026-01-02"),
            (
                "here",
                "2026-01-02 03:04:05.120",
                "DateTime64(2)",
                "2026-01-02 03:04:05.12",
            ),
            (
                "at",
                "1900-01-01 00:00:00",
                "DateTime64(0, 'Asia/Tokyo')",
                "1900-01-01 00:00:00",
            ),
            (
                "fine",
                "2026-01-02 03:04:05.1",
                "DateTime64(3, 'UTC')",
                "2026-01-02 03:04:05.100",
            ),
            (
                "fine",
                "2026-01-02 03:04:05.123456789",
                "DateTime64(9, 'UTC')",
                "2026-01-02 03:04:05.123456789",
            ),
            (
                "key",
                "BFE604B9-c12a-49aa-9bc1-73c64d3921bf",
                "UUID",
                "BFE604B9-c12a-49aa-9bc1-73c64d3921bf",
            ),
            ("from", "1.2.3.4", "IPv4", "1.2.3.4"),
        ] {
            let (sql, params) = written(column, FilterOp::Ge, typed).unwrap();
            assert_eq!(
                sql,
                format!("`{column}` >= CAST({{p1:String}} AS {to})"),
                "{typed}"
            );
            assert_eq!(params, [bound], "{typed}");
        }
    }

    #[test]
    fn a_value_that_is_none_of_its_columns_is_refused() {
        for (column, values) in [
            (
                "id",
                &["-1", "18446744073709551616", "1.5", "1e3", "x", ""][..],
            ),
            ("small", &["256", "300"]),
            (
                "big",
                &["57896044618658097711785492504343953926634992332820282019728792003956564819968"],
            ),
            ("price", &["1.239", "12345678", "1e1", "nan", "."]),
            ("ratio", &["1e39", "x", ""]),
            ("open", &["yes", "2"]),
            (
                "day",
                &[
                    "2026-02-30",
                    "2026-1-5",
                    "1899-12-31",
                    "2300-01-01",
                    "2026-01-02 00:00:00",
                ],
            ),
            (
                "at",
                &[
                    "2026-02-30 00:00:00",
                    "2026-01-02 24:00:00",
                    "2026-01-02 00:00:60",
                    "2026-01-02 00:00:00.",
                    "2026-01-02 00:00:00.1234567890",
                    "2026-01-02 00:00:00Z",
                    "2262-01-01 00:00:00.123456789",
                    "1800-01-01",
                ],
            ),
            ("key", &["bfe604b9", "zfe604b9-c12a-49aa-9bc1-73c64d3921bf"]),
            ("from", &["::1", "1.2.3", "1.2.3.4'"]),
            ("state", &["1"]),
        ] {
            for value in values {
                for op in [FilterOp::Eq, FilterOp::Ne, FilterOp::Lt] {
                    let refused = written(column, op, value).unwrap_err().to_string();
                    assert!(refused.contains(column), "{column} {value}: {refused}");
                }
            }
        }
        assert!(written("state", FilterOp::Contains, "1").is_err());
        assert!(written("tags", FilterOp::Lt, "['a']").is_err());
    }

    #[test]
    fn what_no_type_is_read_of_is_compared_as_it_is_shown() {
        let shown = |column, op, value| written(column, op, value).unwrap().0;
        assert_eq!(
            shown("tags", FilterOp::Eq, "['a','b']"),
            "toString(`tags`) = {p1:String}"
        );
        // A zone that is no name goes nowhere.
        assert_eq!(
            shown("odd", FilterOp::Ne, "2026-01-02"),
            "toString(`odd`) <> {p1:String}"
        );
        assert_eq!(shown("kind", FilterOp::Eq, "a"), "`kind` = {p1:String}");
        assert_eq!(
            shown("kind", FilterOp::Lt, "a"),
            "toString(`kind`) < {p1:String}"
        );
        assert_eq!(
            shown("at", FilterOp::In, "2026-01-02, 2026-01-02 00:00:00.5"),
            "(`at` = CAST({p1:String} AS DateTime('Asia/Tokyo')) OR \
             `at` = CAST({p2:String} AS DateTime64(1, 'Asia/Tokyo')))"
        );
        assert_eq!(shown("id", FilterOp::In, " , "), "1 = 0");
    }

    /// A cell of bytes is shown as such hex too, and is another value.
    #[test]
    fn hex_typed_for_a_text_is_that_text() {
        for hex in ["0xFF00", "0x41", "bfe604b9-c12a-49aa-9bc1-73c64d3921bf"] {
            let (sql, params) = written("title", FilterOp::Eq, hex).unwrap();
            assert_eq!(sql, "`title` = {p1:String}");
            assert_eq!(params, [hex]);
        }
    }

    #[test]
    fn a_list_longer_than_a_statement_takes_is_refused_as_it_is_read() {
        let list = |many: usize| "1,".repeat(many);
        assert!(written("id", FilterOp::In, &list(MAX_PARAMS)).is_ok());
        let error = written("id", FilterOp::In, &list(MAX_PARAMS + 1)).unwrap_err();
        assert_eq!(error, Error::query(TOO_LONG));
    }

    #[test]
    fn a_sorting_key_gives_the_columns_it_starts_with() {
        let key = |sorting: &str, in_key: &[&str]| {
            let in_key: Vec<_> = in_key.iter().map(|name| (*name).to_owned()).collect();
            plain_key(sorting, &in_key)
        };
        assert_eq!(key("id, day", &["id", "day"]), ["id", "day"]);
        assert_eq!(
            key("id, lower(title), day", &["id", "title", "day"]),
            ["id"]
        );
        assert_eq!(key("idx, id", &["id", "idx"]), ["idx", "id"]);
        assert_eq!(
            key(r"`order, by`, `a\` b`, id", &["order, by", "a` b", "id"]),
            ["order, by", "a` b", "id"]
        );
        for none in ["", "id + 1", "id DESC", "file('x')", "-id", "`id", "id,day"] {
            assert!(key(none, &["id", "day"]).is_empty(), "{none}");
        }
        // A name the server does not say is in the key is none of it.
        assert!(key("id", &["day"]).is_empty());
        // One that is no word is written in quotes alone.
        assert!(key("a b", &["a b"]).is_empty());
    }
}
