//! `describe_schema`: the tables of a connection, and what a table is made
//! of.

use serde_json::{Map, Value as Json, json};

use super::{Arguments, Done, Invalid, Note, Tool, schema};
use crate::access::{self, Described, Listing, kept};
use crate::answer::MAX_ANSWER_BYTES;
use crate::gateway::Gateway;
use crate::refusal::Refused;
use crate::stop::Stop;

pub const NAME: &str = "describe_schema";

pub fn tool() -> Tool {
    Tool {
        name: NAME,
        title: "Describe the schema",
        description: "Without `tables`: the names of the tables and views of a connection, \
                      with a rough count of each one's rows, and the names of its other \
                      schemas. With `tables` (at most 20 names): each one's columns with their \
                      types, its primary key, its foreign keys and the keys that point at it, \
                      its indexes and its comment. Write a table of another schema as \
                      schema.table. A table the person hides from you is left out of the list, \
                      and named under `hidden` when you ask for it. A column marked `masked` \
                      may be selected, and answers •••, but not filtered, joined, sorted or \
                      computed on, and neither may any column of its name, in any table; its \
                      default, its comment and the values it may hold are left out, and so is \
                      the comment of its table. A view marked `reads_masked` may not be read: \
                      it reads such a column, or on MySQL reads its table, and its comment \
                      is left out.",
        input: schema(
            json!({
                "connection": {
                    "type": "string",
                    "description": "The connection's name, from list_connections.",
                },
                "tables": {
                    "type": "array",
                    "description": "The tables to describe. Leave it out to list every table.",
                    "items": { "type": "string" },
                },
            }),
            &["connection"],
        ),
    }
}

pub async fn call<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    arguments: &Map<String, Json>,
) -> Result<Done, Invalid> {
    let arguments = Arguments::new(NAME, arguments, &["connection", "tables"])?;
    let connection = arguments.text("connection")?;
    let tables = match arguments.list("tables")? {
        None => None,
        Some(given) => Some(
            given
                .iter()
                .map(|name| name.as_str().map(str::to_owned))
                .collect::<Option<Vec<String>>>()
                .ok_or_else(|| {
                    Invalid::Arguments(format!("{NAME}: `tables` is a list of strings."))
                })?,
        ),
    };
    let mut note = Note {
        request: tables.as_ref().map(|tables| kept(&tables.join(", "))),
        ..Note::default()
    };
    let answer = run(gateway, stop, connection, tables.as_deref(), &mut note).await;
    Ok(Done { answer, note })
}

async fn run<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    connection: &str,
    tables: Option<&[String]>,
    note: &mut Note,
) -> Result<Map<String, Json>, Refused> {
    let listed = access::find(gateway, connection)?;
    note.connection = Some((listed.id.clone(), listed.name.clone()));
    let described = match tables {
        None => list(access::listing(gateway, stop, &listed, None).await?),
        Some(tables) => {
            let mut room = Room::new();
            // Each name comes back at most once more: as not found, or as
            // left out.
            for name in tables {
                room.take(&json!(name));
            }
            // A table is described while the answer has room for it: the
            // database is asked nothing for the names after one that has
            // none.
            let fits = |table: &access::TableDescription| room.take(&table.json());
            describe(access::describe(gateway, stop, &listed, tables, NAME, fits).await?)
        }
    };
    note.rows = Some(described.tables);
    note.columns = described.columns;
    Ok(described.json)
}

/// An answer, with what the log says of it.
struct Answered {
    json: Map<String, Json>,
    tables: u64,
    columns: Option<u64>,
}

/// The tables and views of the connection's own schema, by name, and the
/// names of its other schemas, as much of them as an answer holds. What is
/// hidden was left out.
fn list(listing: Listing) -> Answered {
    let home = listing.schemas.home;
    let mut room = Room::new();
    let mut truncated = false;
    let mut json = Map::new();
    if let Some(home) = &home
        && room.take(&json!(home))
    {
        json.insert("schema".into(), json!(home));
    }
    // The other schemas first, in a quarter of the room at most: a server
    // can have thousands, and the tables are what was asked for.
    let mut for_schemas = Room {
        left: room.left / 4,
    };
    let mut others = Vec::new();
    for name in listing
        .schemas
        .names
        .iter()
        .filter(|name| Some(*name) != home.as_ref())
    {
        let name = json!(name);
        if !for_schemas.take(&name) {
            truncated = true;
            break;
        }
        others.push(name);
    }
    room.left -= room.left / 4 - for_schemas.left;
    let mut tables = Vec::new();
    for object in listing
        .objects
        .map(|(_, objects)| objects)
        .unwrap_or_default()
    {
        let mut entry = Map::new();
        entry.insert("name".into(), json!(object.name));
        entry.insert("kind".into(), json!(object.kind));
        if let Some(rows) = object.rows_estimate {
            entry.insert("rows_estimate".into(), json!(rows));
        }
        if let Some(column) = object.reads_masked {
            entry.insert("reads_masked".into(), json!(column));
        }
        let entry = Json::Object(entry);
        if !room.take(&entry) {
            truncated = true;
            break;
        }
        tables.push(entry);
    }
    let listed = tables.len() as u64;
    json.insert("tables".into(), Json::Array(tables));
    if !others.is_empty() {
        json.insert("other_schemas".into(), Json::Array(others));
    }
    if truncated {
        json.insert("truncated".into(), json!(true));
    }
    Answered {
        json,
        tables: listed,
        columns: None,
    }
}

/// What each name asked for is made of. A name that is no table of the
/// connection is listed as not found, one that is hidden as hidden, and the
/// others are described. Tables that did not fit the answer are named as
/// left out, and so is every name after the first of them.
fn describe(described: Vec<(String, Described)>) -> Answered {
    let mut tables = Vec::new();
    let (mut not_found, mut left_out, mut hidden_ones) = (Vec::new(), Vec::new(), Vec::new());
    let mut columns = 0;
    for (name, what) in described {
        match what {
            Described::NotFound => not_found.push(name),
            Described::Hidden => hidden_ones.push(name),
            Described::LeftOut => left_out.push(name),
            Described::Table(table) => {
                columns += table.columns.len() as u64;
                tables.push(table.json());
            }
        }
    }
    let mut json = Map::new();
    let count = tables.len() as u64;
    json.insert("tables".into(), Json::Array(tables));
    if !not_found.is_empty() {
        json.insert("not_found".into(), json!(not_found));
    }
    if !hidden_ones.is_empty() {
        json.insert("hidden".into(), json!(hidden_ones));
    }
    if !left_out.is_empty() {
        json.insert("truncated".into(), json!(true));
        json.insert("left_out".into(), json!(left_out));
    }
    Answered {
        json,
        tables: count,
        columns: Some(columns),
    }
}

/// What is left of the size an answer may have.
struct Room {
    left: usize,
}

impl Room {
    /// The size, less the answer's own words: its keys and its brackets.
    fn new() -> Self {
        Self {
            left: MAX_ANSWER_BYTES - 200,
        }
    }

    /// Takes the room `value` needs, with the comma after it, and says
    /// whether there was that much.
    fn take(&mut self, value: &Json) -> bool {
        let needs = value.to_string().len() + 1;
        if needs > self.left {
            return false;
        }
        self.left -= needs;
        true
    }
}

#[cfg(test)]
mod tests {
    use tabletist_db::agent::Hidden;
    use tabletist_db::{ObjectKind, ObjectRef, Structure};

    use super::*;
    use crate::access::{places, table, type_of};

    #[test]
    fn a_table_the_catalog_does_not_list_keeps_its_comment_back_for_its_masked_column() {
        use tabletist_db::agent::{Catalog, ColumnName, Tables};
        use tabletist_db::{ColumnInfo, Dialect};
        // A table made after the catalog was read: only the masked
        // column's entry names it.
        let masked: Vec<ColumnName> = vec!["orders.email".parse().unwrap()];
        let hidden = Hidden::masking(
            Dialect::Postgres,
            &Catalog::default(),
            &Tables::All,
            &masked,
        );
        let column = |name: &str| ColumnInfo {
            name: name.into(),
            type_name: "text".into(),
            comment: Some(format!("For example the {name} of ada@example.com")),
            ..ColumnInfo::default()
        };
        let structure = Structure {
            columns: vec![column("id"), column("email")],
            comment: Some("Orders, by the email of ada@example.com".into()),
            ..Structure::default()
        };
        let orders = ObjectRef::new("public", "orders");
        let entry = table(&orders, ObjectKind::Table, false, &structure, &hidden).json();
        assert_eq!(entry["columns"][1]["masked"], json!(true));
        assert!(entry["columns"][1].get("comment").is_none());
        assert!(entry.get("comment").is_none(), "{entry}");
    }

    #[test]
    fn a_masked_columns_type_is_told_without_the_values_mysql_writes_into_it() {
        assert_eq!(type_of("enum('new','paid','shipped')", true), "enum");
        assert_eq!(type_of("SET('a','b')", true), "SET");
        assert_eq!(type_of("enum('new','paid')", false), "enum('new','paid')");
        assert_eq!(type_of("varchar(255)", true), "varchar(255)");
        assert_eq!(type_of("text", true), "text");
        // A name of other letters than ASCII is no MySQL list either.
        assert_eq!(type_of("ééé", true), "ééé");
        assert_eq!(type_of("éé", false), "éé");
    }

    #[test]
    fn a_name_is_looked_for_at_home_first_and_then_by_its_schema() {
        let schemas = ["public".to_owned(), "sales".to_owned()];
        assert_eq!(
            places("book_covers", Some("public"), &schemas),
            [("public", "book_covers")]
        );
        assert_eq!(
            places("sales.customers", Some("public"), &schemas),
            [("public", "sales.customers"), ("sales", "customers")]
        );
        // A dot in a name of the connection's own schema.
        assert_eq!(
            places("v1.events", Some("public"), &schemas),
            [("public", "v1.events")]
        );
        assert_eq!(places("book_covers", None, &schemas), []);
    }

    #[test]
    fn room_is_taken_until_there_is_no_more() {
        let mut room = Room::new();
        let entry = json!("x".repeat(MAX_ANSWER_BYTES / 2 - 200));
        assert!(room.take(&entry));
        assert!(room.take(&entry));
        let left = room.left;
        assert!(!room.take(&entry));
        assert_eq!(room.left, left, "what did not fit took nothing");
        assert!(room.take(&json!("small")));
    }
}
