//! The schema an Ask request sends: plain text, built in one place so the
//! hidden and masked rules that bind agents bind the assistant too.

use tabletist_db::agent::Hidden;
use tabletist_db::{ObjectKind, ObjectRef, Structure};

/// The most table names listed with one request.
pub const MAX_NAMES: usize = 200;

/// The most characters of a default, of one of a column's values or of a
/// comment that go: each is as long as its author liked.
const MAX_WORDS: usize = 200;

/// The most of a column's values that go.
const MAX_VALUES: usize = 50;

/// The database a request is about.
#[derive(Clone, Copy, Debug)]
pub struct Server<'a> {
    /// The engine's name as the person reads it: "PostgreSQL", "MariaDB".
    pub engine: &'a str,
    /// Its version, where it is known.
    pub version: Option<&'a str>,
    /// The schema bare names are read in.
    pub home: &'a str,
}

/// A table a request names, as the catalog describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub object: ObjectRef,
    pub kind: ObjectKind,
    pub structure: Structure,
}

/// What a request sends of the schema, and what it left out. Its `Debug`
/// prints the text's length, not the text.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Sent {
    /// The schema as the provider reads it.
    pub text: String,
    /// The tables whose columns went.
    pub tables: Vec<ObjectRef>,
    /// How many columns of each of `tables` went, in their order.
    pub columns: Vec<usize>,
    /// How many table names went beside them: the names listed, without
    /// those of `tables`.
    pub names: usize,
    /// Tables asked for and hidden from agents.
    pub left_out: Vec<ObjectRef>,
    /// Masked columns that went as name and type, as `table.column`, with
    /// the schema before it for a table outside the home schema.
    pub masked: Vec<String>,
    /// The person's words that went with the schema, where the
    /// connection's Ask switch is on ([`super::knowledge`]).
    pub knowledge: Vec<super::knowledge::Item>,
    /// Those left out whole: too long to go alone, or past
    /// [`super::knowledge::MAX_CHARS`].
    pub knowledge_left: Vec<super::knowledge::Told>,
}

impl std::fmt::Debug for Sent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sent")
            .field("text", &self.text.len())
            .field("tables", &self.tables.len())
            .field("columns", &self.columns.len())
            .field("names", &self.names)
            .field("left_out", &self.left_out.len())
            .field("masked", &self.masked.len())
            .field("knowledge", &self.knowledge.len())
            .field("knowledge_left", &self.knowledge_left.len())
            .finish()
    }
}

/// A table as the schema's text names it: bare in the `home` schema,
/// after its schema outside it.
pub(crate) fn named(home: &str, object: &ObjectRef) -> String {
    match object.schema == home {
        true => object.name.clone(),
        false => format!("{}.{}", object.schema, object.name),
    }
}

/// The schema text of one request: the server, the names of `listed`, and
/// the columns and keys of `tables`. What `hidden` hides from agents does
/// not go, by its name or as a key's target, and a column it masks goes as
/// its name and its type alone. No row and no value of a row goes: the
/// text is made of the catalog.
pub fn schema(
    server: &Server<'_>,
    listed: &[ObjectRef],
    tables: &[Table],
    hidden: &Hidden,
) -> Sent {
    let mut sent = Sent::default();
    let text = &mut sent.text;
    match server.version {
        Some(version) => text.push_str(&format!("engine: {} {version}\n", server.engine)),
        None => text.push_str(&format!("engine: {}\n", server.engine)),
    }
    // A connection whose home schema nothing has named yet: no line says
    // an empty one.
    if !server.home.is_empty() {
        text.push_str(&format!("schema: {}\n", server.home));
    }
    let named = |object: &ObjectRef| named(server.home, object);
    let shown: Vec<&ObjectRef> = listed
        .iter()
        .filter(|object| !hidden.hides(&object.schema, &object.name))
        .collect();
    let more = shown.len().saturating_sub(MAX_NAMES);
    let shown = &shown[..shown.len() - more];
    if !shown.is_empty() {
        let names: Vec<String> = shown.iter().map(|object| named(object)).collect();
        text.push_str(&format!("table names: {}", names.join(", ")));
        if more > 0 {
            text.push_str(&format!(", … and {more} more"));
        }
        text.push('\n');
    }
    for table in tables {
        let object = &table.object;
        if hidden.hides(&object.schema, &object.name) {
            sent.left_out.push(object.clone());
            continue;
        }
        text.push_str(&format!(
            "\n{} {}.{}\n",
            kind(table.kind),
            object.schema,
            object.name
        ));
        // A view that reads a masked column may show it under any name:
        // none of its columns says what its values are.
        let reads_masked = hidden.reads_masked(&object.schema, &object.name).is_some();
        for column in &table.structure.columns {
            let masked = hidden
                .masks(Some(&object.schema), &object.name, &column.name)
                .is_some();
            text.push_str(&format!(
                "  {} {}",
                column.name,
                type_of(&column.type_name, masked || reads_masked)
            ));
            if !column.nullable {
                text.push_str(" not null");
            }
            // What says what a masked column's values are stays here: its
            // default, the values it may hold, and its comment, whose
            // words are its author's and may give one as an example.
            if masked {
                text.push_str(" masked");
                sent.masked
                    .push(format!("{}.{}", named(object), column.name));
            } else if !reads_masked {
                if let Some(default) = &column.default {
                    text.push_str(&format!(" default {}", words(default)));
                }
                if let Some(values) = &column.allowed_values {
                    let mut said: Vec<String> =
                        values.iter().take(MAX_VALUES).map(|v| words(v)).collect();
                    if values.len() > MAX_VALUES {
                        said.push("…".into());
                    }
                    text.push_str(&format!(" values ({})", said.join(", ")));
                }
                if let Some(comment) = &column.comment {
                    text.push_str(&format!(" -- {}", words(comment)));
                }
            }
            text.push('\n');
        }
        if !table.structure.primary_key.is_empty() {
            text.push_str(&format!(
                "  primary key ({})\n",
                table.structure.primary_key.join(", ")
            ));
        }
        // A key to a hidden table would name that table and its columns.
        for key in &table.structure.foreign_keys {
            if hidden.hides(&key.ref_schema, &key.ref_table) {
                continue;
            }
            text.push_str(&format!(
                "  foreign key ({}) -> {}.{}",
                key.columns.join(", "),
                key.ref_schema,
                key.ref_table
            ));
            // SQLite has keys that name no column of their target.
            if !key.ref_columns.is_empty() {
                text.push_str(&format!(" ({})", key.ref_columns.join(", ")));
            }
            text.push('\n');
        }
        sent.tables.push(object.clone());
        sent.columns.push(table.structure.columns.len());
    }
    // A table whose columns went is counted once, as a table.
    let beside = |object: &&&ObjectRef| !sent.tables.contains(**object);
    sent.names = shown.iter().filter(beside).count();
    sent
}

fn kind(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table => "table",
        ObjectKind::View => "view",
        ObjectKind::MaterializedView => "materialized view",
    }
}

/// A column's type as it is sent: a masked one's without the values MySQL
/// writes into it (`enum('new','paid')` is `enum`), as agents are told it.
fn type_of(type_name: &str, masked: bool) -> &str {
    let listed = ["enum(", "set("].iter().any(|kind| {
        type_name
            .get(..kind.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(kind))
    });
    match (masked, listed) {
        (true, true) => type_name.split('(').next().unwrap_or(type_name),
        _ => type_name,
    }
}

/// Words of the catalog's on one line: a line break or a tab as a space,
/// and [`MAX_WORDS`] characters at most, with "…" where they are cut.
fn words(said: &str) -> String {
    let line: String = said
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    match line.char_indices().nth(MAX_WORDS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tabletist_db::agent::{Catalog, ColumnName, Relation, Tables};
    use tabletist_db::{ColumnInfo, Dialect, ForeignKeyInfo};

    fn object(schema: &str, name: &str) -> ObjectRef {
        ObjectRef::new(schema, name)
    }

    fn server() -> Server<'static> {
        Server {
            engine: "PostgreSQL",
            version: Some("17.2"),
            home: "public",
        }
    }

    /// A table whose columns, by name and type, take no null.
    fn table(schema: &str, name: &str, columns: &[(&str, &str)]) -> Table {
        Table {
            object: object(schema, name),
            kind: ObjectKind::Table,
            structure: Structure {
                columns: columns
                    .iter()
                    .map(|(name, type_name)| ColumnInfo {
                        name: (*name).into(),
                        type_name: (*type_name).into(),
                        ..ColumnInfo::default()
                    })
                    .collect(),
                ..Structure::default()
            },
        }
    }

    fn foreign(column: &str, schema: &str, table: &str, to: &str) -> ForeignKeyInfo {
        ForeignKeyInfo {
            columns: vec![column.into()],
            ref_schema: schema.into(),
            ref_table: table.into(),
            ref_columns: vec![to.into()],
            ..ForeignKeyInfo::default()
        }
    }

    /// What `tables` hide and `masked` mask of a PostgreSQL with the four
    /// tables these tests name.
    fn hidden(tables: Tables, masked: &[&str]) -> Hidden {
        let relation = |name: &str| Relation {
            schema: "public".into(),
            name: name.into(),
            depends_on: Vec::new(),
            opaque: false,
            part: false,
            view: false,
        };
        let catalog = Catalog {
            relations: ["orders", "customers", "publishers", "book_covers"]
                .map(relation)
                .into(),
            columns: ["id", "email", "status"]
                .map(|column| ("public".into(), "orders".into(), column.into()))
                .into(),
            ..Catalog::default()
        };
        let masked: Vec<ColumnName> = masked.iter().map(|entry| entry.parse().unwrap()).collect();
        Hidden::masking(Dialect::Postgres, &catalog, &tables, &masked)
    }

    #[test]
    fn each_table_sent_says_how_many_columns_went() {
        let six = [
            ("id", "bigint"),
            ("title", "text"),
            ("width", "int"),
            ("height", "int"),
            ("url", "text"),
            ("publisher_id", "bigint"),
        ];
        let tables = [
            table("public", "book_covers", &six),
            table("public", "publishers", &six[..4]),
        ];
        let sent = schema(&server(), &[], &tables, &hidden(Tables::All, &[]));
        assert_eq!(sent.tables.len(), sent.columns.len());
        assert_eq!(sent.columns, vec![6, 4]);
    }

    #[test]
    fn a_hidden_table_is_left_out_of_the_names_and_of_the_tables() {
        let hidden = hidden(Tables::AllExcept(vec!["customers".parse().unwrap()]), &[]);
        let sent = schema(
            &server(),
            &[object("public", "orders"), object("public", "customers")],
            &[
                table("public", "orders", &[("id", "bigint")]),
                table("public", "customers", &[("email", "text")]),
            ],
            &hidden,
        );
        assert!(!sent.text.contains("customers"), "{}", sent.text);
        assert!(!sent.text.contains("email"), "{}", sent.text);
        assert_eq!(sent.tables, [object("public", "orders")]);
        // The one name that went is the table's own.
        assert_eq!(sent.names, 0);
        assert_eq!(sent.left_out, [object("public", "customers")]);
    }

    #[test]
    fn a_masked_column_goes_as_name_and_type_only() {
        let hidden = hidden(Tables::All, &["orders.email", "orders.status"]);
        let mut orders = table(
            "public",
            "orders",
            &[
                ("id", "bigint"),
                ("email", "text"),
                ("status", "enum('new','paid')"),
            ],
        );
        orders.structure.columns[1].default = Some("'nobody@example.com'".into());
        orders.structure.columns[1].allowed_values = Some(vec!["a@example.com".into()]);
        orders.structure.columns[1].comment = Some("the buyer".into());
        let sent = schema(&server(), &[], &[orders], &hidden);
        assert!(
            sent.text.contains("  email text not null masked\n"),
            "{}",
            sent.text
        );
        assert!(!sent.text.contains("example.com"), "{}", sent.text);
        assert!(!sent.text.contains("the buyer"), "{}", sent.text);
        // The values MySQL writes into a type are values all the same.
        assert!(
            sent.text.contains("  status enum not null masked\n"),
            "{}",
            sent.text
        );
        assert!(!sent.text.contains("paid"), "{}", sent.text);
        assert_eq!(sent.masked, ["orders.email", "orders.status"]);
    }

    #[test]
    fn a_view_that_reads_a_masked_column_says_nothing_of_its_values() {
        let relation = |name: &str, reads: &[&str]| Relation {
            schema: "public".into(),
            name: name.into(),
            depends_on: reads
                .iter()
                .map(|read| ("public".into(), (*read).into()))
                .collect(),
            opaque: false,
            part: false,
            view: !reads.is_empty(),
        };
        let catalog = Catalog {
            relations: vec![relation("orders", &[]), relation("buyers", &["orders"])],
            columns: ["id", "status"]
                .map(|column| ("public".into(), "orders".into(), column.into()))
                .into(),
            ..Catalog::default()
        };
        let masked = ["orders.status".parse().unwrap()];
        let hidden = Hidden::masking(Dialect::Postgres, &catalog, &Tables::default(), &masked);
        let mut buyers = table(
            "public",
            "buyers",
            &[("id", "bigint"), ("state", "order_state")],
        );
        buyers.kind = ObjectKind::View;
        buyers.structure.columns[1].default = Some("'new'".into());
        buyers.structure.columns[1].allowed_values = Some(vec!["new".into(), "paid".into()]);
        buyers.structure.columns[1].comment = Some("paid once the money is in".into());
        let sent = schema(&server(), &[], &[buyers], &hidden);
        // The view's column is not the masked one by its name, and what
        // it holds is that one's values.
        assert!(
            sent.text.contains("  state order_state not null\n"),
            "{}",
            sent.text
        );
        assert!(!sent.text.contains("paid"), "{}", sent.text);
        assert!(!sent.text.contains("'new'"), "{}", sent.text);
        // Nor does the type MySQL writes the values into.
        let mut buyers = table("public", "buyers", &[("state", "enum('new','paid')")]);
        buyers.kind = ObjectKind::View;
        let sent = schema(&server(), &[], &[buyers], &hidden);
        assert!(
            sent.text.contains("  state enum not null\n"),
            "{}",
            sent.text
        );
    }

    #[test]
    fn a_table_is_written_with_its_keys() {
        let mut covers = table(
            "public",
            "book_covers",
            &[("id", "bigint"), ("publisher_id", "bigint")],
        );
        covers.structure.primary_key = vec!["id".into()];
        covers.structure.foreign_keys = vec![foreign("publisher_id", "public", "publishers", "id")];
        let sent = schema(
            &server(),
            &[object("public", "book_covers")],
            &[covers],
            &hidden(Tables::All, &[]),
        );
        assert_eq!(
            sent.text,
            "engine: PostgreSQL 17.2\nschema: public\ntable names: book_covers\n\n\
             table public.book_covers\n  id bigint not null\n  publisher_id bigint not null\n\
             \x20 primary key (id)\n  foreign key (publisher_id) -> public.publishers (id)\n"
        );
        assert_eq!(sent.tables, [object("public", "book_covers")]);
        assert_eq!(sent.names, 0);
        assert!(sent.left_out.is_empty() && sent.masked.is_empty());
    }

    #[test]
    fn a_foreign_key_to_a_hidden_table_is_left_out() {
        let hidden = hidden(Tables::AllExcept(vec!["publishers".parse().unwrap()]), &[]);
        let mut covers = table(
            "public",
            "book_covers",
            &[("id", "bigint"), ("publisher_id", "bigint")],
        );
        covers.structure.primary_key = vec!["id".into()];
        covers.structure.foreign_keys = vec![foreign("publisher_id", "public", "publishers", "id")];
        let sent = schema(&server(), &[], &[covers], &hidden);
        assert!(!sent.text.contains("foreign key"), "{}", sent.text);
        assert!(!sent.text.contains("publishers"), "{}", sent.text);
        assert!(sent.text.contains("  primary key (id)\n"), "{}", sent.text);
        assert_eq!(sent.tables, [object("public", "book_covers")]);
    }

    #[test]
    fn no_more_than_the_limit_of_names_goes() {
        let listed: Vec<_> = (0..300)
            .map(|n| object("public", &format!("t{n}")))
            .collect();
        let sent = schema(&server(), &listed, &[], &hidden(Tables::All, &[]));
        assert_eq!(sent.names, MAX_NAMES);
        assert!(
            sent.text.ends_with("t198, t199, … and 100 more\n"),
            "{}",
            sent.text
        );
        assert!(!sent.text.contains("t200"), "{}", sent.text);
    }

    #[test]
    fn the_names_counted_are_the_ones_that_went_beside_the_tables() {
        let listed: Vec<_> = (0..300)
            .map(|n| object("public", &format!("t{n}")))
            .collect();
        let none = hidden(Tables::All, &[]);
        // One table among the names that go, and one past them.
        let tables = [
            table("public", "t7", &[("id", "bigint")]),
            table("public", "t250", &[("id", "bigint")]),
        ];
        let sent = schema(&server(), &listed, &tables, &none);
        assert_eq!(sent.tables.len(), 2);
        assert_eq!(sent.names, MAX_NAMES - 1);
        // A hidden name is left out before the names are counted.
        let hides = hidden(Tables::AllExcept(vec!["orders".parse().unwrap()]), &[]);
        let listed = [
            object("public", "orders"),
            object("public", "customers"),
            object("public", "publishers"),
        ];
        let tables = [table("public", "customers", &[("id", "bigint")])];
        let sent = schema(&server(), &listed, &tables, &hides);
        assert_eq!(sent.names, 1);
    }

    #[test]
    fn a_column_no_rule_masks_says_its_default_its_values_and_its_comment() {
        let mut orders = table("public", "orders", &[("status", "text"), ("note", "text")]);
        orders.structure.columns[0].default = Some("'new'".into());
        orders.structure.columns[0].allowed_values = Some(vec!["new".into(), "paid".into()]);
        orders.structure.columns[0].comment = Some("where it\nstands".into());
        orders.structure.columns[1].nullable = true;
        let sent = schema(&server(), &[], &[orders], &hidden(Tables::All, &[]));
        assert_eq!(
            sent.text,
            "engine: PostgreSQL 17.2\nschema: public\n\n\
             table public.orders\n\
             \x20 status text not null default 'new' values (new, paid) -- where it stands\n\
             \x20 note text\n"
        );
    }

    #[test]
    fn a_view_is_named_as_one_and_another_schemas_name_goes_with_its_schema() {
        let mut recent = table("audit", "recent", &[("id", "bigint")]);
        recent.kind = ObjectKind::View;
        let mut totals = table("audit", "totals", &[("sum", "numeric")]);
        totals.kind = ObjectKind::MaterializedView;
        let server = Server {
            engine: "SQLite",
            version: None,
            home: "public",
        };
        let sent = schema(
            &server,
            &[object("public", "orders"), object("audit", "recent")],
            &[recent, totals],
            &hidden(Tables::All, &[]),
        );
        assert_eq!(
            sent.text,
            "engine: SQLite\nschema: public\ntable names: orders, audit.recent\n\n\
             view audit.recent\n  id bigint not null\n\n\
             materialized view audit.totals\n  sum numeric not null\n"
        );
    }

    #[test]
    fn a_server_with_no_home_schema_names_none() {
        let server = Server {
            engine: "SQLite",
            version: None,
            home: "",
        };
        let sent = schema(
            &server,
            &[object("main", "orders")],
            &[],
            &hidden(Tables::All, &[]),
        );
        assert_eq!(sent.text, "engine: SQLite\ntable names: main.orders\n");
    }

    #[test]
    fn a_long_default_is_cut() {
        let mut orders = table("public", "orders", &[("id", "bigint")]);
        orders.structure.columns[0].default = Some("x".repeat(1000));
        let sent = schema(&server(), &[], &[orders], &hidden(Tables::All, &[]));
        let cut = format!(" default {}…\n", "x".repeat(MAX_WORDS));
        assert!(sent.text.ends_with(&cut), "{}", sent.text);
    }
}
