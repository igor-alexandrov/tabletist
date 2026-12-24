//! What a saved query takes: its parameters, their types, and how a
//! caller's values are read against them and put in the statement's
//! placeholders. The desktop's form, the library's checks and the service
//! that runs a published query all read values here, so that each refuses
//! the same value with the same words.
//!
//! A value is never written into a statement: it is bound to a placeholder
//! of the dialect's own ([`tabletist_db::agent::placeholders`]). A problem
//! names the parameter, never the value: a value may be anything.

use std::fmt;

use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value as Json};

/// The most parameters a query has, and the most values one run sends:
/// as many as a statement may be sent ([`tabletist_db::agent::MAX_PARAMS`]).
pub const MAX_PARAMETERS: usize = tabletist_db::agent::MAX_PARAMS;

/// The most bytes of a run's values together, as the caller wrote them.
pub const MAX_VALUES_BYTES: usize = 100_000;

/// The most characters of a text value.
pub const MAX_TEXT_CHARS: usize = 10_000;

/// The most significant digits of a decimal.
pub use tabletist_db::agent::values::MAX_DECIMAL_DIGITS;

/// The canonical forms, which the database layer checks again.
pub use tabletist_db::agent::values::{date, decimal, timestamp};

/// The most `choices` a text parameter has, and the most characters of one.
pub const MAX_CHOICES: usize = 100;
pub const MAX_CHOICE_CHARS: usize = 200;

/// The most characters of a parameter's description.
pub const MAX_PARAMETER_DESCRIPTION_CHARS: usize = 200;

/// How deep a caller's JSON may nest. A value is a scalar, so anything
/// deeper than an object of scalars is refused long before this.
const MAX_JSON_DEPTH: usize = 16;

/// A parameter's type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamType {
    Text,
    Integer,
    Decimal,
    Boolean,
    Date,
    Timestamp,
    /// A type a newer version wrote: kept as it was, and a query with one
    /// is never run.
    Unknown(String),
}

impl ParamType {
    /// The word a file and a caller read it as.
    pub fn key(&self) -> &str {
        match self {
            Self::Text => "text",
            Self::Integer => "integer",
            Self::Decimal => "decimal",
            Self::Boolean => "boolean",
            Self::Date => "date",
            Self::Timestamp => "timestamp",
            Self::Unknown(written) => written,
        }
    }

    fn of(written: &str) -> Self {
        match written {
            "text" => Self::Text,
            "integer" => Self::Integer,
            "decimal" => Self::Decimal,
            "boolean" => Self::Boolean,
            "date" => Self::Date,
            "timestamp" => Self::Timestamp,
            other => Self::Unknown(other.to_owned()),
        }
    }

    /// Whether this version can read a value of it.
    pub fn is_known(&self) -> bool {
        match self {
            Self::Text
            | Self::Integer
            | Self::Decimal
            | Self::Boolean
            | Self::Date
            | Self::Timestamp => true,
            Self::Unknown(_) => false,
        }
    }
}

impl Serialize for ParamType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for ParamType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let written = String::deserialize(deserializer)?;
        Ok(Self::of(&written))
    }
}

/// One parameter of a query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ParamType,
    /// What it is, for whoever gives it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Whether it may be null.
    #[serde(default)]
    pub nullable: bool,
    /// For a text parameter: the values it may have, and no others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
}

/// Whether `name` may name a query or a parameter: a word a shell, a URL
/// and a JSON key take without quoting, of at most 63 characters, a small
/// letter first.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && name.len() <= 63
        && chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

/// Why a query's parameters do not fit its statement, or themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContractFault {
    TooMany,
    BadName(usize),
    SameName(String),
    /// A parameter's description or choices are longer than they may be.
    TooLong(String),
    /// Choices on a parameter that is not text, or none at all.
    Choices(String),
    /// The statement takes `expected` values, and `slots` gives `given`.
    SlotCount {
        expected: usize,
        given: usize,
    },
    /// A slot names no parameter.
    NoSuchParameter(usize),
    /// A parameter no slot takes.
    Unused(String),
}

impl fmt::Display for ContractFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooMany => write!(f, "A query has at most {MAX_PARAMETERS} parameters."),
            Self::BadName(index) => write!(
                f,
                "Parameter {} has a name that is not a lowercase word of letters, digits and \
                 underscores, a letter first, of at most 63 characters.",
                index + 1
            ),
            Self::SameName(name) => write!(f, "Two parameters are called {name}."),
            Self::TooLong(name) => write!(
                f,
                "Parameter {name} has a description of more than \
                 {MAX_PARAMETER_DESCRIPTION_CHARS} characters, or more than {MAX_CHOICES} \
                 choices, or a choice of more than {MAX_CHOICE_CHARS} characters."
            ),
            Self::Choices(name) => write!(
                f,
                "Parameter {name} has choices: only a text parameter may, and then at least one."
            ),
            Self::SlotCount { expected, given } => write!(
                f,
                "The statement takes {expected} values, and its placeholders are given {given} \
                 parameters."
            ),
            Self::NoSuchParameter(slot) => write!(
                f,
                "Placeholder {} names a parameter the query does not have.",
                slot + 1
            ),
            Self::Unused(name) => write!(f, "No placeholder takes parameter {name}."),
        }
    }
}

/// Checks `parameters` against themselves and against a statement that
/// takes `placeholders` values, filled in order by `slots`: each slot names
/// a parameter, and each parameter is in a slot.
pub fn check_contract(
    parameters: &[Parameter],
    slots: &[usize],
    placeholders: usize,
) -> Result<(), ContractFault> {
    if parameters.len() > MAX_PARAMETERS || slots.len() > MAX_PARAMETERS {
        return Err(ContractFault::TooMany);
    }
    for (index, parameter) in parameters.iter().enumerate() {
        if !valid_name(&parameter.name) {
            return Err(ContractFault::BadName(index));
        }
        if parameters[..index]
            .iter()
            .any(|before| before.name == parameter.name)
        {
            return Err(ContractFault::SameName(parameter.name.clone()));
        }
        let long = parameter.description.chars().count() > MAX_PARAMETER_DESCRIPTION_CHARS
            || parameter.choices.as_ref().is_some_and(|choices| {
                choices.len() > MAX_CHOICES
                    || choices
                        .iter()
                        .any(|choice| choice.chars().count() > MAX_CHOICE_CHARS)
            });
        if long {
            return Err(ContractFault::TooLong(parameter.name.clone()));
        }
        let choices_fit = match (&parameter.kind, &parameter.choices) {
            (_, None) => true,
            (ParamType::Text, Some(choices)) => !choices.is_empty(),
            (_, Some(_)) => false,
        };
        if !choices_fit {
            return Err(ContractFault::Choices(parameter.name.clone()));
        }
    }
    if slots.len() != placeholders {
        return Err(ContractFault::SlotCount {
            expected: placeholders,
            given: slots.len(),
        });
    }
    if let Some(slot) = slots.iter().position(|index| *index >= parameters.len()) {
        return Err(ContractFault::NoSuchParameter(slot));
    }
    if let Some(unused) = (0..parameters.len()).find(|index| !slots.contains(index)) {
        return Err(ContractFault::Unused(parameters[unused].name.clone()));
    }
    Ok(())
}

/// A value as a caller gave it: the text of a `--param` or a form's field,
/// or a value of a JSON object.
#[derive(Clone, PartialEq)]
pub enum Given {
    Text(String),
    Json(Json),
}

/// Without the value.
impl fmt::Debug for Given {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text(_) => "Text(..)",
            Self::Json(_) => "Json(..)",
        })
    }
}

impl Given {
    fn bytes(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Json(json) => json.to_string().len(),
        }
    }
}

/// A value read by its parameter's type, ready to be sent. Decimals,
/// dates and timestamps are their canonical text: the database reads them
/// as the placeholder's type, with every digit.
#[derive(Clone, PartialEq, Eq)]
pub enum Bound {
    /// A null of the parameter's type: a database that types its values
    /// (BigQuery) is sent a null of that type.
    Null(tabletist_db::agent::Typed),
    Bool(bool),
    Int(i64),
    Text(String),
    Decimal(String),
    Date(String),
    Timestamp(String),
}

/// Without the value.
impl fmt::Debug for Bound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Null(_) => "Null",
            Self::Bool(_) => "Bool(..)",
            Self::Int(_) => "Int(..)",
            Self::Text(_) => "Text(..)",
            Self::Decimal(_) => "Decimal(..)",
            Self::Date(_) => "Date(..)",
            Self::Timestamp(_) => "Timestamp(..)",
        })
    }
}

impl Bound {
    /// The value as the database layer sends it, which checks its form
    /// again.
    pub fn param(self) -> tabletist_db::agent::Param {
        use tabletist_db::agent::Param;
        match self {
            Self::Null(typed) => Param::NullOf(typed),
            Self::Bool(value) => Param::Bool(value),
            Self::Int(value) => Param::Int(value),
            Self::Text(value) => Param::Text(value),
            Self::Decimal(value) => Param::Decimal(value),
            Self::Date(value) => Param::Date(value),
            Self::Timestamp(value) => Param::Timestamp(value),
        }
    }
}

/// Why a caller's values were not taken. Each names a parameter, never a
/// value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Missing(String),
    Unknown(String),
    Twice(String),
    /// Null, for a parameter that may not be, or from text.
    Null(String),
    /// Not a value of the parameter's type: the type's word, and what it
    /// takes.
    NotOfType {
        name: String,
        kind: String,
    },
    NotAChoice(String),
    /// A parameter whose type this version does not know.
    UnknownType(String),
    TooMany,
    TooLarge,
}

impl Problem {
    /// The refusal's code: every one is the caller's values.
    pub fn code(&self) -> &'static str {
        crate::refusal::code::INVALID_PARAMS
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "Parameter {name} is missing."),
            Self::Unknown(name) => {
                let name: String = name.chars().take(63).collect();
                write!(f, "The query has no parameter {name}.")
            }
            Self::Twice(name) => write!(f, "Parameter {name} is given twice."),
            Self::Null(name) => write!(
                f,
                "Parameter {name} is null, and it may not be. A null is given only as a JSON \
                 null, to a parameter that may be null."
            ),
            Self::NotOfType { name, kind } => {
                write!(f, "Parameter {name} is not a {kind}: {}", takes(kind))
            }
            Self::NotAChoice(name) => {
                write!(f, "Parameter {name} is not one of the values it may have.")
            }
            Self::UnknownType(name) => write!(
                f,
                "Parameter {name} has a type this version of Tabletist does not know."
            ),
            Self::TooMany => write!(f, "A query is given at most {MAX_PARAMETERS} values."),
            Self::TooLarge => write!(
                f,
                "The values are more than {MAX_VALUES_BYTES} bytes together."
            ),
        }
    }
}

/// What a type takes, for a sentence.
fn takes(kind: &str) -> String {
    match kind {
        "text" => format!("a string without NUL, of at most {MAX_TEXT_CHARS} characters."),
        "integer" => "a whole number from -9223372036854775808 to 9223372036854775807.".into(),
        "decimal" => format!(
            "digits with an optional minus and a point, at most {MAX_DECIMAL_DIGITS} of them, \
             given as text (a JSON string), never as a JSON number."
        ),
        "boolean" => "true or false.".into(),
        "date" => "a date written YYYY-MM-DD.".into(),
        "timestamp" => {
            "a date and time written YYYY-MM-DD HH:MM[:SS[.ffffff]], without a zone.".into()
        }
        _ => "a value this version can read.".into(),
    }
}

/// Reads `given` as a value of `parameter`.
pub fn read_value(parameter: &Parameter, given: &Given) -> Result<Bound, Problem> {
    let name = &parameter.name;
    let wrong = || Problem::NotOfType {
        name: name.clone(),
        kind: parameter.kind.key().to_owned(),
    };
    use tabletist_db::agent::Typed;
    // A type this version cannot read takes no value, null neither.
    let typed = match &parameter.kind {
        ParamType::Unknown(_) => return Err(Problem::UnknownType(name.clone())),
        ParamType::Text => Typed::Text,
        ParamType::Integer => Typed::Int,
        ParamType::Decimal => Typed::Decimal,
        ParamType::Boolean => Typed::Bool,
        ParamType::Date => Typed::Date,
        ParamType::Timestamp => Typed::Timestamp,
    };
    if let Given::Json(Json::Null) = given {
        return match parameter.nullable {
            true => Ok(Bound::Null(typed)),
            false => Err(Problem::Null(name.clone())),
        };
    }
    let bound = match (&parameter.kind, given) {
        (ParamType::Unknown(_), _) => return Err(Problem::UnknownType(name.clone())),
        (ParamType::Text, Given::Text(text) | Given::Json(Json::String(text))) => {
            if text.contains('\0') || text.chars().count() > MAX_TEXT_CHARS {
                return Err(wrong());
            }
            if let Some(choices) = &parameter.choices
                && !choices.contains(text)
            {
                return Err(Problem::NotAChoice(name.clone()));
            }
            Bound::Text(text.clone())
        }
        (ParamType::Integer, Given::Text(text) | Given::Json(Json::String(text))) => {
            Bound::Int(integer(text).ok_or_else(wrong)?)
        }
        (ParamType::Integer, Given::Json(Json::Number(number))) => {
            Bound::Int(number.as_i64().ok_or_else(wrong)?)
        }
        (ParamType::Decimal, Given::Text(text) | Given::Json(Json::String(text))) => {
            Bound::Decimal(decimal(text).ok_or_else(wrong)?)
        }
        (ParamType::Boolean, Given::Text(text)) => match text.as_str() {
            "true" => Bound::Bool(true),
            "false" => Bound::Bool(false),
            _ => return Err(wrong()),
        },
        (ParamType::Boolean, Given::Json(Json::Bool(value))) => Bound::Bool(*value),
        (ParamType::Date, Given::Text(text) | Given::Json(Json::String(text))) => {
            Bound::Date(date(text).ok_or_else(wrong)?)
        }
        (ParamType::Timestamp, Given::Text(text) | Given::Json(Json::String(text))) => {
            Bound::Timestamp(timestamp(text).ok_or_else(wrong)?)
        }
        _ => return Err(wrong()),
    };
    Ok(bound)
}

/// Reads a caller's `given` values, by name, against `parameters`, and
/// puts them in the order `slots` fills the placeholders. A name given
/// twice, an unknown one and a missing one are refused, in that order of
/// looking.
pub fn bind(
    parameters: &[Parameter],
    slots: &[usize],
    given: &[(String, Given)],
) -> Result<Vec<Bound>, Problem> {
    if given.len() > MAX_PARAMETERS {
        return Err(Problem::TooMany);
    }
    let bytes: usize = given
        .iter()
        .map(|(name, value)| name.len() + value.bytes())
        .sum();
    if bytes > MAX_VALUES_BYTES {
        return Err(Problem::TooLarge);
    }
    for (index, (name, _)) in given.iter().enumerate() {
        if given[..index].iter().any(|(before, _)| before == name) {
            return Err(Problem::Twice(name.clone()));
        }
        if !parameters.iter().any(|parameter| parameter.name == *name) {
            return Err(Problem::Unknown(name.clone()));
        }
    }
    let mut read = Vec::with_capacity(parameters.len());
    for parameter in parameters {
        let value = given
            .iter()
            .find(|(name, _)| *name == parameter.name)
            .map(|(_, value)| value)
            .ok_or_else(|| Problem::Missing(parameter.name.clone()))?;
        read.push(read_value(parameter, value)?);
    }
    slots
        .iter()
        .map(|index| read.get(*index).cloned().ok_or(Problem::TooMany))
        .collect()
}

/// `-?[0-9]+` within a signed 64-bit integer.
fn integer(text: &str) -> Option<i64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Why a caller's JSON object was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrictError {
    /// Not JSON, or not an object.
    NotAnObject,
    /// A key that stands twice in one object, at any depth.
    DuplicateKey,
    /// Nested deeper than any value needs.
    TooDeep,
    TooLarge,
}

impl fmt::Display for StrictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAnObject => "The values are not one JSON object.",
            Self::DuplicateKey => "The values give a key twice in one object.",
            Self::TooDeep => "The values are nested deeper than a value may be.",
            Self::TooLarge => "The values are more than 100000 bytes.",
        })
    }
}

/// Reads `text` as one JSON object, refusing a key that stands twice in an
/// object at any depth (`serde_json`'s own reading keeps the last one,
/// without a word) and nesting past what a value needs. Its keys in the
/// order written.
pub fn strict_object(text: &str) -> Result<Vec<(String, Json)>, StrictError> {
    if text.len() > MAX_VALUES_BYTES {
        return Err(StrictError::TooLarge);
    }
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let read = Strict::read(&mut deserializer, 0).map_err(|error| {
        let message = error.to_string();
        match () {
            () if message.starts_with(DUPLICATE) => StrictError::DuplicateKey,
            () if message.starts_with(DEEP) => StrictError::TooDeep,
            () => StrictError::NotAnObject,
        }
    })?;
    deserializer.end().map_err(|_| StrictError::NotAnObject)?;
    match read {
        Strict::Object(entries) => Ok(entries),
        Strict::Value(_) => Err(StrictError::NotAnObject),
    }
}

const DUPLICATE: &str = "tabletist: duplicate key";
const DEEP: &str = "tabletist: too deep";

/// A value as [`strict_object`] reads it: the top object keeps its keys'
/// order and every key.
enum Strict {
    Object(Vec<(String, Json)>),
    Value(Json),
}

impl Strict {
    fn read<'de, D: Deserializer<'de>>(deserializer: D, depth: usize) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor { depth, top: true })
    }
}

struct StrictVisitor {
    depth: usize,
    /// Whether this is the top value, whose keys are kept in order.
    top: bool,
}

/// One value inside the top one, read with the same refusals.
struct Inner {
    depth: usize,
}

impl<'de> de::DeserializeSeed<'de> for Inner {
    type Value = Json;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Json, D::Error> {
        if self.depth > MAX_JSON_DEPTH {
            return Err(de::Error::custom(DEEP));
        }
        match deserializer.deserialize_any(StrictVisitor {
            depth: self.depth,
            top: false,
        })? {
            Strict::Value(value) => Ok(value),
            Strict::Object(entries) => Ok(Json::Object(entries.into_iter().collect())),
        }
    }
}

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Strict;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Strict, E> {
        Ok(Strict::Value(Json::Bool(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Strict, E> {
        Ok(Strict::Value(Json::from(value)))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Strict, E> {
        Ok(Strict::Value(Json::from(value)))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Strict, E> {
        Ok(Strict::Value(
            serde_json::Number::from_f64(value).map_or(Json::Null, Json::Number),
        ))
    }

    fn visit_str<E>(self, value: &str) -> Result<Strict, E> {
        Ok(Strict::Value(Json::String(value.to_owned())))
    }

    fn visit_string<E>(self, value: String) -> Result<Strict, E> {
        Ok(Strict::Value(Json::String(value)))
    }

    fn visit_unit<E>(self) -> Result<Strict, E> {
        Ok(Strict::Value(Json::Null))
    }

    fn visit_none<E>(self) -> Result<Strict, E> {
        Ok(Strict::Value(Json::Null))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Strict, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(Inner {
            depth: self.depth + 1,
        })? {
            items.push(item);
        }
        Ok(Strict::Value(Json::Array(items)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Strict, A::Error> {
        let mut entries: Vec<(String, Json)> = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            if entries.iter().any(|(seen, _)| *seen == key) {
                return Err(de::Error::custom(DUPLICATE));
            }
            let value = map.next_value_seed(Inner {
                depth: self.depth + 1,
            })?;
            entries.push((key, value));
        }
        match self.top {
            true => Ok(Strict::Object(entries)),
            false => Ok(Strict::Value(Json::Object(
                entries.into_iter().collect::<Map<_, _>>(),
            ))),
        }
    }
}

#[cfg(test)]
mod tests;
