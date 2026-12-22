//! The person's own words about a connection's tables, columns and how its
//! data fits together, as the app hands them to the gateway: only those the
//! person shared with programs, whose words are still the ones shared, on
//! the target and database they were shared for. They authorize nothing.
//!
//! Each is checked again when it would be sent ([`crate::operations`]): its
//! table must be found and not hidden, mask no column and read no masked
//! one, and have the shape it had when it was shared. A column's must not
//! be masked and must have its type. Guidance goes only where every object
//! it is about passes the same checks. Only a session of revision 3 is
//! told any of them: MCP and older command lines are answered as before.

/// A column of an object as it was when a description was shared: its
/// name and type, as the catalog gave them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeColumn {
    pub name: String,
    pub kind: String,
}

/// What a table's own description says, and the columns the table had
/// when it was shared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    pub shape: Vec<ShapeColumn>,
}

/// A column's description, with the type it had when it was shared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnNote {
    pub name: String,
    pub kind: String,
    pub text: String,
}

/// The descriptions of one table: its own, and its columns'.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableNote {
    pub schema: String,
    pub table: String,
    pub text: Option<Said>,
    pub columns: Vec<ColumnNote>,
}

/// An object guidance is about: a table, or a column of one, with its
/// shape when the guidance was shared (the table's columns, or the
/// column alone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub schema: String,
    pub table: String,
    pub column: Option<String>,
    pub shape: Vec<ShapeColumn>,
}

impl Place {
    /// How a caller is told it: `schema.table` or `schema.table.column`.
    pub fn written(&self) -> String {
        match &self.column {
            Some(column) => format!("{}.{}.{column}", self.schema, self.table),
            None => format!("{}.{}", self.schema, self.table),
        }
    }
}

/// A business definition or a join, and what it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuidanceNote {
    pub title: String,
    pub text: String,
    pub about: Vec<Place>,
}

/// Everything shared with programs of one connection.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Notes {
    pub tables: Vec<TableNote>,
    pub guidance: Vec<GuidanceNote>,
}

impl Notes {
    /// The descriptions of `schema`.`table`, where any was shared.
    pub fn of(&self, schema: &str, table: &str) -> Option<&TableNote> {
        self.tables
            .iter()
            .find(|note| note.schema == schema && note.table == table)
    }

    pub fn is_empty(&self) -> bool {
        self.tables.is_empty() && self.guidance.is_empty()
    }
}

/// Whether `columns` (the catalog's names and types now) are `shape`, in
/// order, name for name and type for type.
pub fn same_shape<'a>(
    shape: &[ShapeColumn],
    columns: impl ExactSizeIterator<Item = (&'a str, &'a str)>,
) -> bool {
    shape.len() == columns.len()
        && shape
            .iter()
            .zip(columns)
            .all(|(was, (name, kind))| was.name == name && was.kind == kind)
}
