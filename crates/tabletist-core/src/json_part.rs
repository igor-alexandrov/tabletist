//! One part of a JSON document, found by its place in it: its value as the
//! document writes it, and the expression that reads it from its column.
//! The row panel's tree copies them (`ui::json_view`, Copy value and Copy
//! path).
//!
//! A place is a list of indices, never of keys: the third member, then its
//! second item. A `json` value may name a key twice, and its place tells
//! the two apart. Both read the document's own text, not the tree's copy of
//! it, which cuts long strings and writes hidden characters out.

use std::fmt::Write as _;

use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use tabletist_db::{Dialect, Driver, Value, ValueKind};

/// The engine a path is written for: a connection's dialect, with MariaDB
/// apart from MySQL, as it has neither JSON arrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Postgres,
    MySql,
    MariaDb,
    /// A MySQL session whose server has not said yet which it is (its
    /// version is not known: not asked yet, or the asking failed).
    MySqlOrMariaDb,
    Sqlite,
    BigQuery,
    DuckDb,
    ClickHouse,
}

impl Engine {
    /// The engine of a session on `driver` whose server named itself
    /// `version` (`MariaDB 11.4.2`), where that is known. Until it is, a
    /// MySQL session's paths are written in the form both servers read.
    pub fn of(driver: Driver, version: Option<&str>) -> Self {
        match (driver, version) {
            (Driver::Postgres, _) => Self::Postgres,
            (Driver::MySql, Some(version)) if version.starts_with("MariaDB") => Self::MariaDb,
            (Driver::MySql, Some(_)) => Self::MySql,
            (Driver::MySql, None) => Self::MySqlOrMariaDb,
            (Driver::Sqlite, _) => Self::Sqlite,
            (Driver::BigQuery, _) => Self::BigQuery,
            (Driver::Files, _) => Self::DuckDb,
            (Driver::ClickHouse, _) => Self::ClickHouse,
            // Never asked: a Redis window has no row panel, and no SQL to
            // read a path with.
            (Driver::Redis, _) => Self::DuckDb,
        }
    }

    fn dialect(self) -> Dialect {
        match self {
            Self::Postgres => Dialect::Postgres,
            Self::MySql | Self::MariaDb | Self::MySqlOrMariaDb => Dialect::MySql,
            Self::Sqlite => Dialect::Sqlite,
            Self::BigQuery => Dialect::BigQuery,
            Self::DuckDb => Dialect::DuckDb,
            Self::ClickHouse => Dialect::ClickHouse,
        }
    }
}

/// One step down a document: into a member, by its key, or an item.
#[derive(Debug, PartialEq)]
enum Step {
    Key(String),
    Item(usize),
}

/// The value at `place` in `source`, as Copy value gives it: a string's
/// text, without its quotes and with its escapes undone; anything else as
/// `source` writes it (a number's digits, `true`, an object with its keys
/// in their order and its spacing). None where `source` is no JSON or has
/// nothing at `place`.
pub fn value(source: &str, place: &[usize]) -> Option<String> {
    let (_, part) = part(source, place)?;
    let text = part.get();
    Some(match text.as_bytes().first() {
        // A string with a lone surrogate (`"\ud800"`) is no Rust string:
        // it is given as it is written.
        Some(b'"') => serde_json::from_str(text).unwrap_or_else(|_| text.to_owned()),
        _ => text.to_owned(),
    })
}

/// The expression that reads the part at `place` of the document in the
/// column `column` (its name as the database has it, of `kind`), on
/// `engine`: as text for a value, as JSON for an object or an array. None
/// for the whole document, whose expression is the column, and where
/// `source` has nothing at `place`.
pub fn path(
    source: &str,
    place: &[usize],
    engine: Engine,
    column: &str,
    kind: ValueKind,
) -> Option<String> {
    if place.is_empty() {
        return None;
    }
    let (steps, part) = part(source, place)?;
    let document = matches!(part.get().as_bytes().first(), Some(b'{' | b'['));
    let dialect = engine.dialect();
    let name = dialect.ident(column);
    let literal = |text: &str| dialect.value_literal(&Value::Text(text.into()), ValueKind::Text);
    Some(match engine {
        Engine::Postgres => {
            let mut out = name.into_owned();
            // PostgreSQL's arrows read json and jsonb, not text.
            if kind == ValueKind::Text {
                out.push_str("::jsonb");
            }
            for (at, step) in steps.iter().enumerate() {
                let arrow = if at + 1 == steps.len() && !document {
                    "->>"
                } else {
                    "->"
                };
                match step {
                    Step::Key(key) => {
                        let _ = write!(out, "{arrow}{}", literal(key));
                    }
                    Step::Item(index) => {
                        let _ = write!(out, "{arrow}{index}");
                    }
                }
            }
            out
        }
        Engine::MySql | Engine::Sqlite => {
            let arrow = if document { "->" } else { "->>" };
            format!("{name}{arrow}{}", literal(&json_path(&steps)))
        }
        // DuckDB's arrows take a string as a key only where it reads as no
        // path of its own (`$x`, `/x` and the empty key do), and its JSON
        // path reads neither the empty key nor an escaped line break: a
        // JSON Pointer reads every key.
        Engine::DuckDb => {
            let arrow = if document { "->" } else { "->>" };
            format!("{name}{arrow}{}", literal(&pointer(&steps)))
        }
        Engine::MariaDb | Engine::BigQuery => {
            let function = if document { "JSON_QUERY" } else { "JSON_VALUE" };
            format!("{function}({name}, {})", literal(&json_path(&steps)))
        }
        // Reads text that is JSON and a `JSON` column alike. Items count
        // from 1; a number or a boolean is no string to take out.
        Engine::ClickHouse => {
            let function = match part.get().as_bytes().first() {
                Some(b'"') => "JSONExtractString",
                _ => "JSONExtractRaw",
            };
            let mut out = format!("{function}(toString({name})");
            for step in &steps {
                let _ = match step {
                    Step::Key(key) => write!(out, ", {}", literal(key)),
                    Step::Item(index) => write!(out, ", {}", index + 1),
                };
            }
            out.push(')');
            out
        }
        // What MySQL's arrows stand for, which MariaDB reads too.
        Engine::MySqlOrMariaDb => {
            let extract = format!("JSON_EXTRACT({name}, {})", literal(&json_path(&steps)));
            if document {
                extract
            } else {
                format!("JSON_UNQUOTE({extract})")
            }
        }
    })
}

/// `steps` as a JSON path: `$.metadata.tags[0]`, a key that is not a
/// plain word written as a JSON string (`$."cover art"`, `$."a\nb"`): MySQL
/// refuses a raw line break or tab in one.
fn json_path(steps: &[Step]) -> String {
    let mut path = String::from("$");
    for step in steps {
        match step {
            Step::Key(key) if plain(key) => {
                path.push('.');
                path.push_str(key);
            }
            Step::Key(key) => {
                path.push('.');
                // A string always writes as JSON.
                path.push_str(&serde_json::to_string(key).unwrap_or_default());
            }
            Step::Item(index) => {
                let _ = write!(path, "[{index}]");
            }
        }
    }
    path
}

/// `steps` as a JSON Pointer: `/metadata/tags/0`, a key's `~` written `~0`
/// and its `/` written `~1`.
fn pointer(steps: &[Step]) -> String {
    let mut pointer = String::new();
    for step in steps {
        pointer.push('/');
        match step {
            Step::Key(key) => pointer.push_str(&key.replace('~', "~0").replace('/', "~1")),
            Step::Item(index) => {
                let _ = write!(pointer, "{index}");
            }
        }
    }
    pointer
}

/// Whether `key` can stand bare in a JSON path: a letter or `_`, then
/// letters, digits and `_`.
fn plain(key: &str) -> bool {
    let mut characters = key.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// The part at `place` in `source`, as its text there, and the steps down
/// to it.
fn part<'a>(source: &'a str, place: &[usize]) -> Option<(Vec<Step>, &'a RawValue)> {
    let mut part: &RawValue = serde_json::from_str(source).ok()?;
    let mut steps = Vec::with_capacity(place.len());
    for &index in place {
        let text = part.get();
        let (step, inner) = match text.as_bytes().first()? {
            b'{' => {
                let Members(members) = serde_json::from_str(text).ok()?;
                let (key, inner) = members.into_iter().nth(index)?;
                (Step::Key(key), inner)
            }
            b'[' => {
                let items: Vec<&RawValue> = serde_json::from_str(text).ok()?;
                (Step::Item(index), *items.get(index)?)
            }
            _ => return None,
        };
        steps.push(step);
        part = inner;
    }
    Some((steps, part))
}

/// An object's members in the order its text has them, each value as its
/// text: serde_json's own map sorts its keys and keeps one of two alike.
struct Members<'a>(Vec<(String, &'a RawValue)>);

impl<'de> serde::Deserialize<'de> for Members<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Of;

        impl<'de> Visitor<'de> for Of {
            type Value = Members<'de>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Members<'de>, A::Error> {
                let mut members = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(member) = map.next_entry::<String, &'de RawValue>()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }

        deserializer.deserialize_map(Of)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A book cover's `image_data`, as the database stores it.
    const COVER: &str = r#"{"id": "a/b.jpg", "metadata": {"size": 6024, "ratio": 1.50, "big": 1e300, "tags": ["blue", "gold"], "filename": "print-cover.jpg", "cover art": true, "it's": null}}"#;

    #[test]
    fn a_value_is_copied_as_its_text() {
        // A nested string, without its quotes.
        assert_eq!(value(COVER, &[1, 4]).as_deref(), Some("print-cover.jpg"));
        // Numbers as the document writes them, not as a float prints.
        assert_eq!(value(COVER, &[1, 0]).as_deref(), Some("6024"));
        assert_eq!(value(COVER, &[1, 1]).as_deref(), Some("1.50"));
        assert_eq!(value(COVER, &[1, 2]).as_deref(), Some("1e300"));
        assert_eq!(value(COVER, &[1, 5]).as_deref(), Some("true"));
        assert_eq!(value(COVER, &[1, 6]).as_deref(), Some("null"));
        // An item of an array.
        assert_eq!(value(COVER, &[1, 3, 1]).as_deref(), Some("gold"));
    }

    #[test]
    fn an_object_or_an_array_is_copied_as_the_document_writes_it() {
        assert_eq!(
            value(COVER, &[1, 3]).as_deref(),
            Some(r#"["blue", "gold"]"#)
        );
        let metadata = value(COVER, &[1]).unwrap();
        assert!(metadata.starts_with(r#"{"size": 6024, "ratio": 1.50,"#));
        assert!(metadata.ends_with(r#""it's": null}"#));
        // The whole document, with what is round it left off.
        assert_eq!(value(" [1, 2] \n", &[]).as_deref(), Some("[1, 2]"));
    }

    #[test]
    fn a_string_is_copied_whole_with_its_escapes_undone() {
        // 5,000 characters, past the 2,000 the tree shows.
        let long = "x".repeat(5_000);
        let source = format!(r#"{{"note": "{long}"}}"#);
        assert_eq!(value(&source, &[0]), Some(long));
        // Escapes undone, and a hidden character (the document's `\u202E`)
        // as it is, not written out as the tree writes it.
        let source = r#"{"a": "line\none \"quoted\" \u202Eend"}"#;
        assert_eq!(
            value(source, &[0]).as_deref(),
            Some("line\none \"quoted\" \u{202E}end")
        );
    }

    #[test]
    fn a_key_named_twice_is_found_by_its_place() {
        let source = r#"{"a": 1, "a": 2}"#;
        assert_eq!(value(source, &[0]).as_deref(), Some("1"));
        assert_eq!(value(source, &[1]).as_deref(), Some("2"));
        // A path names the key, and cannot: SQLite reads the first of the
        // two, PostgreSQL's json the last. A known limit.
        assert_eq!(
            path(source, &[1], Engine::Sqlite, "meta", ValueKind::Json).as_deref(),
            Some("meta->>'$.a'")
        );
    }

    #[test]
    fn nothing_is_found_past_the_document() {
        assert_eq!(value(COVER, &[9]), None);
        assert_eq!(value(COVER, &[0, 0]), None, "a string has no parts");
        assert_eq!(value("not json", &[]), None);
        assert_eq!(
            path(COVER, &[9], Engine::Postgres, "image_data", ValueKind::Json),
            None
        );
    }

    #[test]
    fn the_whole_document_has_no_path() {
        assert_eq!(
            path(COVER, &[], Engine::Postgres, "image_data", ValueKind::Json),
            None
        );
    }

    /// The path of the part at `place` of COVER in `image_data`, a JSON
    /// column, on `engine`.
    fn cover(engine: Engine, place: &[usize]) -> String {
        path(COVER, place, engine, "image_data", ValueKind::Json).unwrap()
    }

    #[test]
    fn each_engine_writes_a_value_s_path_as_text() {
        let place = [1, 4];
        assert_eq!(
            cover(Engine::Postgres, &place),
            "image_data->'metadata'->>'filename'"
        );
        assert_eq!(
            cover(Engine::DuckDb, &place),
            "image_data->>'/metadata/filename'"
        );
        assert_eq!(
            cover(Engine::MySql, &place),
            "image_data->>'$.metadata.filename'"
        );
        assert_eq!(
            cover(Engine::Sqlite, &place),
            "image_data->>'$.metadata.filename'"
        );
        assert_eq!(
            cover(Engine::MariaDb, &place),
            "JSON_VALUE(image_data, '$.metadata.filename')"
        );
        assert_eq!(
            cover(Engine::BigQuery, &place),
            "JSON_VALUE(image_data, '$.metadata.filename')"
        );
    }

    #[test]
    fn each_engine_writes_an_object_s_path_as_json() {
        let place = [1];
        assert_eq!(cover(Engine::Postgres, &place), "image_data->'metadata'");
        assert_eq!(cover(Engine::DuckDb, &place), "image_data->'/metadata'");
        assert_eq!(cover(Engine::MySql, &place), "image_data->'$.metadata'");
        assert_eq!(cover(Engine::Sqlite, &place), "image_data->'$.metadata'");
        assert_eq!(
            cover(Engine::MariaDb, &place),
            "JSON_QUERY(image_data, '$.metadata')"
        );
        assert_eq!(
            cover(Engine::BigQuery, &place),
            "JSON_QUERY(image_data, '$.metadata')"
        );
        // An array is a document too.
        assert_eq!(
            cover(Engine::Postgres, &[1, 3]),
            "image_data->'metadata'->'tags'"
        );
    }

    #[test]
    fn an_item_is_an_index() {
        let place = [1, 3, 1];
        assert_eq!(
            cover(Engine::Postgres, &place),
            "image_data->'metadata'->'tags'->>1"
        );
        assert_eq!(
            cover(Engine::MySql, &place),
            "image_data->>'$.metadata.tags[1]'"
        );
        assert_eq!(
            cover(Engine::BigQuery, &place),
            "JSON_VALUE(image_data, '$.metadata.tags[1]')"
        );
        assert_eq!(
            cover(Engine::DuckDb, &place),
            "image_data->>'/metadata/tags/1'"
        );
        // A document that is an array.
        assert_eq!(
            path(
                "[[1, 2]]",
                &[0, 1],
                Engine::Sqlite,
                "pairs",
                ValueKind::Json
            )
            .as_deref(),
            Some("pairs->>'$[0][1]'")
        );
    }

    #[test]
    fn a_key_that_is_no_plain_word_is_quoted() {
        // A space: quoted in a JSON path, a string as any key is in the
        // arrows.
        assert_eq!(
            cover(Engine::Postgres, &[1, 5]),
            "image_data->'metadata'->>'cover art'"
        );
        assert_eq!(
            cover(Engine::MySql, &[1, 5]),
            r#"image_data->>'$.metadata."cover art"'"#
        );
        // A quote: each engine's string writes it its own way.
        assert_eq!(
            cover(Engine::Postgres, &[1, 6]),
            "image_data->'metadata'->>'it''s'"
        );
        assert_eq!(
            cover(Engine::Sqlite, &[1, 6]),
            r#"image_data->>'$.metadata."it''s"'"#
        );
        assert_eq!(
            cover(Engine::BigQuery, &[1, 6]),
            r#"JSON_VALUE(image_data, '$.metadata."it\'s"')"#
        );
        // A double quote and a backslash are escaped in the JSON path, and
        // MySQL's string doubles the backslashes.
        let source = r#"{"a\"b\\c": 1}"#;
        assert_eq!(
            path(source, &[0], Engine::Sqlite, "meta", ValueKind::Json).as_deref(),
            Some(r#"meta->>'$."a\"b\\c"'"#)
        );
        assert_eq!(
            path(source, &[0], Engine::MySql, "meta", ValueKind::Json).as_deref(),
            Some(r#"meta->>'$."a\\"b\\\\c"'"#)
        );
        // A line break or a tab is written as JSON writes it: MySQL reads
        // the escape in a path, and refuses the raw character.
        let source = r#"{"a\nb\tc": 1}"#;
        assert_eq!(
            path(source, &[0], Engine::Sqlite, "meta", ValueKind::Json).as_deref(),
            Some(r#"meta->>'$."a\nb\tc"'"#)
        );
        assert_eq!(
            path(source, &[0], Engine::MySql, "meta", ValueKind::Json).as_deref(),
            Some(r#"meta->>'$."a\\nb\\tc"'"#)
        );
        // DuckDB's JSON Pointer reads every key: those its arrows would take
        // for paths of their own, the empty key, a line break; `~` and `/`
        // escaped.
        for (source, want) in [
            (r#"{"$x": 1}"#, "meta->>'/$x'"),
            (r#"{"": 1}"#, "meta->>'/'"),
            (r#"{"a\nb": 1}"#, "meta->>'/a\nb'"),
            (r#"{"a/b~c": 1}"#, "meta->>'/a~1b~0c'"),
            (r#"{"it's": 1}"#, "meta->>'/it''s'"),
        ] {
            assert_eq!(
                path(source, &[0], Engine::DuckDb, "meta", ValueKind::Json).as_deref(),
                Some(want),
                "{source}"
            );
        }
        // A digit first is no plain word either.
        assert_eq!(
            path(
                r#"{"2024": 1}"#,
                &[0],
                Engine::Sqlite,
                "meta",
                ValueKind::Json
            )
            .as_deref(),
            Some(r#"meta->>'$."2024"'"#)
        );
    }

    #[test]
    fn a_column_is_quoted_where_it_must_be() {
        let source = r#"{"a": 1}"#;
        let on = |engine, column| path(source, &[0], engine, column, ValueKind::Json).unwrap();
        assert_eq!(on(Engine::Postgres, "Image Data"), r#""Image Data"->>'a'"#);
        assert_eq!(on(Engine::MySql, "order"), "`order`->>'$.a'");
        assert_eq!(
            on(Engine::BigQuery, "my col"),
            "JSON_VALUE(`my col`, '$.a')"
        );
    }

    #[test]
    fn a_text_column_is_cast_on_postgres_alone() {
        let source = r#"{"tags": ["a"]}"#;
        let on = |engine| path(source, &[0, 0], engine, "notes", ValueKind::Text).unwrap();
        assert_eq!(on(Engine::Postgres), "notes::jsonb->'tags'->>0");
        assert_eq!(on(Engine::DuckDb), "notes->>'/tags/0'");
        assert_eq!(on(Engine::MySql), "notes->>'$.tags[0]'");
    }

    #[test]
    fn mariadb_is_told_from_mysql_by_its_version() {
        assert_eq!(
            Engine::of(Driver::MySql, Some("MariaDB 11.4.2")),
            Engine::MariaDb
        );
        assert_eq!(
            Engine::of(Driver::MySql, Some("MySQL 8.4.3")),
            Engine::MySql
        );
        // Not known (not asked yet, or the asking failed): the form both
        // servers read.
        assert_eq!(Engine::of(Driver::MySql, None), Engine::MySqlOrMariaDb);
        let unknown = |place: &[usize]| {
            path(
                COVER,
                place,
                Engine::MySqlOrMariaDb,
                "image_data",
                ValueKind::Json,
            )
            .unwrap()
        };
        assert_eq!(
            unknown(&[1, 4]),
            "JSON_UNQUOTE(JSON_EXTRACT(image_data, '$.metadata.filename'))"
        );
        assert_eq!(unknown(&[1]), "JSON_EXTRACT(image_data, '$.metadata')");
        assert_eq!(
            Engine::of(Driver::Postgres, Some("PostgreSQL 17.2")),
            Engine::Postgres
        );
        assert_eq!(Engine::of(Driver::Files, None), Engine::DuckDb);
        // ClickHouse's own functions, its items counted from 1.
        assert_eq!(Engine::of(Driver::ClickHouse, None), Engine::ClickHouse);
        let on = |place: &[usize]| {
            let source = r#"{"a'b": {"tags": ["x", 2]}}"#;
            let (engine, kind) = (Engine::ClickHouse, ValueKind::Text);
            path(source, place, engine, "notes", kind).unwrap()
        };
        assert_eq!(
            on(&[0, 0, 0]),
            "JSONExtractString(toString(notes), 'a''b', 'tags', 1)"
        );
        assert_eq!(
            on(&[0, 0, 1]),
            "JSONExtractRaw(toString(notes), 'a''b', 'tags', 2)"
        );
    }
}
