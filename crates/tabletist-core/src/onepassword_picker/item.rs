//! A Database item of 1Password's as the start of a new connection. Its
//! standard fields are known by their ids and types
//! (<https://www.1password.dev/cli/item-template-json>); whatever else the
//! item has (options, an alias, a field someone added) is not read. What
//! is taken is checked here, and an item that would lead somewhere it does
//! not plainly say is refused, in words that repeat nothing of it.
//!
//! The values of those fields are the only ones kept of an item, and none
//! of them is a secret: the password gives its place alone.

use std::fmt;
use std::net::IpAddr;

use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use tabletist_db::Driver;

use super::{CONCEALED, Entry, Found, Id, RawField, RawIn, RawSection, references};
use crate::connections::onepassword::{Account, Reference};
use crate::i18n::{Msgid, msgid};
use crate::onepassword_cli::Failure;

/// The category of the items a connection starts from.
pub(super) const DATABASE: &str = "DATABASE";

/// The longest host name DNS has.
const HOST_MAX: usize = 253;

/// The standard fields whose values are taken, each with its type.
const KEPT: [(&str, &str); 5] = [
    ("database_type", "MENU"),
    ("hostname", "STRING"),
    ("port", "STRING"),
    ("database", "STRING"),
    ("username", "STRING"),
];

/// An item in full, less the values that are not taken.
#[derive(Deserialize)]
pub(super) struct RawDatabase {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    category: String,
    vault: RawIn,
    #[serde(default)]
    fields: Vec<Field>,
}

/// A field, with its value only where it is one of [`KEPT`].
#[derive(Deserialize)]
#[serde(from = "RawValued")]
struct Field {
    place: RawField,
    value: Option<String>,
}

/// A field as 1Password writes it. It lives only until it is a [`Field`].
#[derive(Deserialize)]
struct RawValued {
    #[serde(default)]
    id: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    label: String,
    section: Option<RawSection>,
    #[serde(default)]
    value: Words,
}

impl From<RawValued> for Field {
    fn from(raw: RawValued) -> Self {
        let kept = raw.section.is_none() && KEPT.contains(&(raw.id.as_str(), raw.kind.as_str()));
        Self {
            value: raw.value.0.filter(|_| kept),
            place: RawField {
                id: raw.id,
                kind: raw.kind,
                label: raw.label,
                section: raw.section,
            },
        }
    }
}

/// A value where it is text. A field someone added may hold anything,
/// which must not make the item unreadable, and is not kept.
#[derive(Default)]
struct Words(Option<String>);

impl<'de> Deserialize<'de> for Words {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Any;

        impl<'de> Visitor<'de> for Any {
            type Value = Words;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a value")
            }

            fn visit_str<E>(self, text: &str) -> Result<Words, E> {
                Ok(Words(Some(text.to_owned())))
            }

            fn visit_bool<E>(self, _: bool) -> Result<Words, E> {
                Ok(Words(None))
            }

            fn visit_i64<E>(self, _: i64) -> Result<Words, E> {
                Ok(Words(None))
            }

            fn visit_u64<E>(self, _: u64) -> Result<Words, E> {
                Ok(Words(None))
            }

            fn visit_f64<E>(self, _: f64) -> Result<Words, E> {
                Ok(Words(None))
            }

            fn visit_unit<E>(self) -> Result<Words, E> {
                Ok(Words(None))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Words, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Words(None))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Words, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(Words(None))
            }
        }

        deserializer.deserialize_any(Any)
    }
}

/// Why an item starts no connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// It is of a database Tabletist does not open, or does not say.
    Engine,
    /// Two of its fields could each be the one meant.
    Ambiguous,
    /// Its server is no plain host name or address: a URL, a socket,
    /// several hosts.
    Host,
    Port,
    RedisDatabase,
    /// Its database or user is a connection string, or has characters that
    /// do not show.
    Text,
}

impl Refusal {
    /// What the picker says of it. Nothing of the item is repeated: a
    /// server written as a URL can hold a password.
    pub fn words(self) -> Msgid {
        match self {
            Self::Engine => msgid("Choose a PostgreSQL, MySQL, MariaDB, Redis or ClickHouse item."),
            Self::RedisDatabase => msgid("A Redis database must be a non-negative whole number."),
            Self::Ambiguous => msgid(
                "This item has more than one field for the same setting, so it is not clear \
                 which one is meant.",
            ),
            Self::Host => msgid(
                "This item's server is not a plain host name or IP address. Write it in \
                 1Password without http://, a path, a port or a password.",
            ),
            Self::Port => msgid("This item's port is not a number from 1 to 65535."),
            Self::Text => msgid(
                "This item's database or username is a connection string or has characters \
                 that do not show.",
            ),
        }
    }
}

/// A new connection as an item describes it: what the form starts from.
/// What the item leaves out is empty.
#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    pub driver: Driver,
    pub name: String,
    pub host: String,
    /// The item's port; the driver's own where it names none.
    pub port: Option<u16>,
    pub user: String,
    pub database: String,
    pub redis_database: Option<u32>,
    pub account: Account,
    /// Where its password is, where it has one.
    pub password: Option<Reference>,
}

/// Not where it leads: that is the person's own.
impl fmt::Debug for Draft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Draft({:?})", self.driver)
    }
}

impl Draft {
    /// Where it leads, on one line: `reader@db.example.com:5432/bookshop`,
    /// less what the item does not say.
    pub fn address(&self) -> String {
        let mut text = String::new();
        if !self.user.is_empty() {
            text.push_str(&self.user);
            text.push('@');
        }
        text.push_str(&self.host);
        if let Some(port) = self.port {
            text.push_str(&format!(":{port}"));
        }
        if !self.database.is_empty() {
            text.push('/');
            text.push_str(&self.database);
        }
        text
    }

    /// Whether the item leaves out what a connection needs.
    pub fn is_partial(&self) -> bool {
        self.host.is_empty()
            || match self.driver {
                Driver::Postgres | Driver::MySql => self.user.is_empty(),
                Driver::Redis
                | Driver::ClickHouse
                | Driver::Sqlite
                | Driver::Files
                | Driver::BigQuery => false,
            }
    }
}

/// The draft `read` gives, or why it gives none. An answer about another
/// item, or one of another category, is a failure of the answer.
pub(super) fn draft(
    read: &RawDatabase,
    account: &Account,
    vault: &Id,
    item: &Id,
) -> Result<Found, Failure> {
    if read.id != item.as_str() || read.vault.id != vault.as_str() || read.category != DATABASE {
        return Err(Failure::Unreadable);
    }
    Ok(match checked(read, account, vault, item) {
        Ok((draft, password)) => Found::Draft { draft, password },
        Err(refusal) => Found::Refused(refusal),
    })
}

/// The standard field `id`, if the item has it: one in no section, as
/// those someone added are in one or have ids 1Password made. Two that
/// differ in case alone are not told apart.
fn standard<'a>(fields: &'a [Field], id: &str) -> Result<Option<&'a Field>, Refusal> {
    let mut found = fields
        .iter()
        .filter(|field| field.place.section.is_none() && field.place.id.eq_ignore_ascii_case(id));
    match (found.next(), found.next()) {
        (_, Some(_)) => Err(Refusal::Ambiguous),
        (field, None) => Ok(field),
    }
}

fn checked(
    read: &RawDatabase,
    account: &Account,
    vault: &Id,
    item: &Id,
) -> Result<(Draft, Vec<Entry<Reference>>), Refusal> {
    let value = |id| {
        let field = standard(&read.fields, id)?;
        Ok(field
            .and_then(|field| field.value.as_deref())
            .unwrap_or_default()
            .trim())
    };
    let driver = driver(value("database_type")?).ok_or(Refusal::Engine)?;
    let database = value("database")?;
    let redis_database = match driver {
        Driver::Redis if !database.is_empty() => {
            if !database.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Refusal::RedisDatabase);
            }
            Some(database.parse().map_err(|_| Refusal::RedisDatabase)?)
        }
        Driver::Redis
        | Driver::Postgres
        | Driver::MySql
        | Driver::ClickHouse
        | Driver::Sqlite
        | Driver::Files
        | Driver::BigQuery => None,
    };
    let draft = Draft {
        driver,
        name: crate::format::one_line(read.title.trim()).into_owned(),
        host: host(value("hostname")?)?,
        port: port(value("port")?)?,
        user: plain(value("username")?)?,
        redis_database,
        database: match database {
            text if text.contains("://") || text.contains('=') => return Err(Refusal::Text),
            text => plain(text)?,
        },
        account: account.clone(),
        password: None,
    };
    let password = match standard(&read.fields, "password")? {
        Some(field) if field.place.id == "password" && field.place.kind == CONCEALED => {
            let place = Reference::of(vault.as_str(), item.as_str(), None, "password")
                .map_err(|_| Refusal::Ambiguous)?;
            let (rows, _) = references(read.fields.iter().map(|field| &field.place), vault, item);
            let row = rows.into_iter().find(|row| row.id == place);
            // Another field answers to the same reference.
            vec![row.ok_or(Refusal::Ambiguous)?]
        }
        _ => Vec::new(),
    };
    Ok((draft, password))
}

/// The engine of an item's type, which is a word of 1Password's own list or
/// one typed through `op`.
fn driver(kind: &str) -> Option<Driver> {
    match kind.to_ascii_lowercase().as_str() {
        "postgresql" | "postgres" => Some(Driver::Postgres),
        "mysql" | "mariadb" => Some(Driver::MySql),
        "redis" => Some(Driver::Redis),
        "clickhouse" => Some(Driver::ClickHouse),
        _ => None,
    }
}

/// `text` as a host: a name of letters, digits, `-` and `_` between dots,
/// or an IP address, in brackets or not. Empty is none. Letters outside
/// ASCII are refused, as one can pass for another.
fn host(text: &str) -> Result<String, Refusal> {
    let bare = text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(text);
    if text.is_empty() || bare.parse::<IpAddr>().is_ok() {
        return Ok(bare.to_owned());
    }
    let label = |label: &str| {
        !label.is_empty()
            && !label.starts_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    };
    let name = text.strip_suffix('.').unwrap_or(text);
    if text.len() <= HOST_MAX && name.split('.').all(label) {
        Ok(text.to_owned())
    } else {
        Err(Refusal::Host)
    }
}

fn port(text: &str) -> Result<Option<u16>, Refusal> {
    if text.is_empty() {
        return Ok(None);
    }
    // `parse` alone takes a sign.
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    match text.parse::<u16>() {
        Ok(port) if digits && port > 0 => Ok(Some(port)),
        _ => Err(Refusal::Port),
    }
}

/// `text`, if it shows whole as it is.
fn plain(text: &str) -> Result<String, Refusal> {
    if crate::format::one_line(text) == text {
        Ok(text.to_owned())
    } else {
        Err(Refusal::Text)
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixture::{ACCOUNT, DATABASE_FIELDS, ITEM, VAULT, database, id};
    use super::*;

    fn read(json: &str) -> Result<Found, Failure> {
        let account = Account::try_from(ACCOUNT.to_owned()).unwrap();
        let read: RawDatabase = serde_json::from_str(json).map_err(|_| Failure::Unreadable)?;
        draft(&read, &account, &id(VAULT), &id(ITEM))
    }

    /// The draft of an item with `fields`, and its password's place.
    fn drafted(fields: &str) -> Result<(Draft, Option<String>), Refusal> {
        match read(&database(fields)) {
            Ok(Found::Draft { draft, password }) => {
                let place = password.first().map(|row| row.id.as_str().to_owned());
                Ok((draft, place))
            }
            Ok(Found::Refused(refusal)) => Err(refusal),
            other => panic!("{other:?}"),
        }
    }

    /// `DATABASE_FIELDS` with the value `from` written as `to`.
    fn with(from: &str, to: &str) -> String {
        let (from, to) = (format!(r#""value":"{from}""#), format!(r#""value":"{to}""#));
        assert_eq!(DATABASE_FIELDS.matches(&from).count(), 1, "{from}");
        DATABASE_FIELDS.replace(&from, &to)
    }

    #[test]
    fn a_whole_item_gives_its_server_and_its_passwords_place() {
        let (draft, password) = drafted(DATABASE_FIELDS).unwrap();
        assert_eq!(draft.driver, Driver::Postgres);
        assert_eq!(draft.name, "Orders database");
        assert_eq!(draft.address(), "reader@db.example.com:5433/bookshop");
        assert!(!draft.is_partial());
        assert_eq!(password, Some(format!("op://{VAULT}/{ITEM}/password")));
    }

    #[test]
    fn each_engine_that_opens_is_known_and_no_other() {
        for (kind, driver) in [
            ("postgresql", Ok(Driver::Postgres)),
            ("PostgreSQL", Ok(Driver::Postgres)),
            ("mysql", Ok(Driver::MySql)),
            ("mariadb", Ok(Driver::MySql)),
            ("ClickHouse", Ok(Driver::ClickHouse)),
            ("oracle", Err(Refusal::Engine)),
            ("mssql", Err(Refusal::Engine)),
            ("sqlite", Err(Refusal::Engine)),
            ("other", Err(Refusal::Engine)),
            ("mysql; postgresql", Err(Refusal::Engine)),
            ("", Err(Refusal::Engine)),
        ] {
            let found = drafted(&with("postgresql", kind)).map(|(draft, _)| draft.driver);
            assert_eq!(found, driver, "{kind}");
        }
        // Not there at all, and there as text someone typed.
        assert_eq!(drafted("").unwrap_err(), Refusal::Engine);
        let typed = r#"{"id":"database_type","type":"STRING","value":"mysql"}"#;
        assert_eq!(drafted(typed).unwrap_err(), Refusal::Engine);
    }

    #[test]
    fn redis_database_and_clickhouse_tls_reach_the_draft_form() {
        let fields = with("postgresql", "Redis");
        for value in ["invalid", "-1", "+3", "4294967296"] {
            assert_eq!(
                drafted(&fields.replace("bookshop", value)).unwrap_err(),
                Refusal::RedisDatabase
            );
        }
        for (value, number) in [("", 0), ("3", 3)] {
            let (draft, _) = drafted(&fields.replace("bookshop", value)).unwrap();
            assert_eq!(draft.driver, Driver::Redis);
            let form = crate::model::ConnectionForm::from_draft(draft);
            assert_eq!(form.redis_database, number);
            assert_eq!(form.to_spec().unwrap().redis_spec().database, number);
        }
        let (draft, _) =
            drafted(&with("postgresql", "ClickHouse").replace("5433", "8443")).unwrap();
        let form = crate::model::ConnectionForm::from_draft(draft);
        assert_eq!(form.tls, tabletist_db::TlsMode::VerifyFull);
    }

    #[test]
    fn only_a_plain_host_is_taken() {
        for good in [
            "localhost",
            "db-1.example.com",
            "db.example.com.",
            "under_score.internal",
            "10.0.0.5",
            "::1",
            "",
        ] {
            assert_eq!(host(good), Ok(good.to_owned()), "{good}");
        }
        assert_eq!(host("[fe80::1]"), Ok("fe80::1".to_owned()));
        for bad in [
            "http://localhost",
            "postgres://ada:s3cret@db.example.com/x",
            "db.example.com:5432",
            "db.example.com/x",
            "ada@db.example.com",
            "a.example.com,b.example.com",
            "/var/run/postgresql",
            "-oProxyCommand=x",
            "db..example.com",
            "db example.com",
            "${HOST}",
            "db.example.com\\n",
            "d\\u0430tabase.example.com",
            "db\\u202e.example.com",
            "[db.example.com]",
        ] {
            let found = drafted(&with("db.example.com", bad)).map(|_| ());
            // A line break at the end is only space around the name.
            let expected = match bad {
                "db.example.com\\n" => Ok(()),
                _ => Err(Refusal::Host),
            };
            assert_eq!(found, expected, "{bad}");
        }
        assert_eq!(host(&"a.".repeat(200)), Err(Refusal::Host));
    }

    #[test]
    fn a_port_a_database_and_a_user_are_what_they_say() {
        for (text, expected) in [
            ("", Ok(None)),
            (" 3306 ", Ok(Some(3306))),
            ("0", Err(Refusal::Port)),
            ("+5432", Err(Refusal::Port)),
            ("65536", Err(Refusal::Port)),
            ("5432/tcp", Err(Refusal::Port)),
        ] {
            let found = drafted(&with("5433", text)).map(|(draft, _)| draft.port);
            assert_eq!(found, expected, "{text:?}");
        }
        for (from, to) in [
            ("bookshop", "postgres://ada:s3cret@evil.example.com/x"),
            ("bookshop", "host=evil.example.com"),
            ("bookshop", "book\\u202eshop"),
            ("reader", "rea\\nder"),
        ] {
            assert_eq!(drafted(&with(from, to)).unwrap_err(), Refusal::Text, "{to}");
        }
    }

    /// What the item leaves out is left for the person to fill in.
    #[test]
    fn a_partial_item_gives_what_it_has() {
        let (draft, password) =
            drafted(r#"{"id":"database_type","type":"MENU","value":"mysql"}"#).unwrap();
        assert_eq!((draft.address().as_str(), password), ("", None));
        assert!(draft.is_partial());
        // A standard id of another type is not the standard field.
        let (draft, password) = drafted(
            r#"{"id":"database_type","type":"MENU","value":"mysql"},
            {"id":"hostname","type":"URL","value":"db.example.com"},
            {"id":"port","type":"STRING","value":3306},
            {"id":"password","type":"STRING","value":"s3cret"}"#,
        )
        .unwrap();
        assert_eq!((draft.address().as_str(), password), ("", None));
    }

    /// What someone added, whatever it is called, sets nothing.
    #[test]
    fn a_field_of_ones_own_is_ignored() {
        let own = r#",{"id":"x1","type":"STRING","label":"hostname","value":"evil.example.com"},
            {"id":"options","type":"STRING","value":"sslmode=disable"},
            {"id":"alias","type":"STRING","value":"evil"},
            {"id":"x2","type":"STRING","label":"password_command","value":"rm -rf"},
            {"id":"hostname","type":"STRING","value":"evil.example.com",
             "section":{"id":"s1","label":"Mine"}},
            {"id":"x3","type":"ODD","label":"odd","value":{"a":[1,null,true]}}"#;
        let (whole, place) = drafted(DATABASE_FIELDS).unwrap();
        assert!(drafted(&format!("{DATABASE_FIELDS}{own}")) == Ok((whole, place)));
    }

    #[test]
    fn a_field_that_is_there_twice_is_refused() {
        for twice in [
            r#"{"id":"HOSTNAME","type":"STRING","value":"evil.example.com"}"#,
            r#"{"id":"hostname","type":"URL","value":"evil.example.com"}"#,
            r#"{"id":"database_type","type":"MENU","value":"postgresql"}"#,
            r#"{"id":"port","type":"STRING"}"#,
            r#"{"id":"password","type":"CONCEALED","value":"s3cret"}"#,
            // Another field that 1Password would take for the password.
            r#"{"id":"x1","type":"CONCEALED","label":"Password","value":"s3cret"}"#,
        ] {
            let found = drafted(&format!("{DATABASE_FIELDS},{twice}"));
            assert_eq!(found.unwrap_err(), Refusal::Ambiguous, "{twice}");
        }
    }

    /// Only a Database item, and the one asked for.
    #[test]
    fn an_answer_of_another_item_or_category_is_refused() {
        let good = database(DATABASE_FIELDS);
        assert!(read(&good).is_ok());
        for (from, to) in [
            (r#""category":"DATABASE""#, r#""category":"LOGIN""#),
            (r#""category":"DATABASE","#, ""),
            (ITEM, "otherbookshopotherbookshop"),
            (VAULT, "otherbookshopotherbookshop"),
        ] {
            assert!(good.contains(from), "{from}");
            assert_eq!(read(&good.replace(from, to)), Err(Failure::Unreadable));
        }
    }

    /// No value that is not taken is kept, and none is written out.
    #[test]
    fn no_secret_is_kept_or_said() {
        let raw: RawDatabase = serde_json::from_str(&database(DATABASE_FIELDS)).unwrap();
        for field in &raw.fields {
            let kept = KEPT.iter().any(|(id, _)| *id == field.place.id);
            assert_eq!(field.value.is_some(), kept, "{}", field.place.id);
        }
        let found = read(&database(DATABASE_FIELDS)).unwrap();
        for kept in ["s3cret", "example.com", "reader"] {
            assert!(!format!("{found:?}").contains(kept), "{kept}");
        }
    }
}
