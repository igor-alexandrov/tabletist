//! The way back along a foreign key: the keys of other tables, and of the
//! table itself, that point at the row the row panel shows, and how many
//! rows hold it through each.
//!
//! What they are comes from the table's structure and costs nothing. How
//! many rows hold the row costs a statement for each key, so it is asked
//! only while the panel's section is open, for a row the cursor rests on,
//! and only as far as [`MOST`] rows.

use std::time::{Duration, Instant};

use tabletist_db::{Counted, Dialect, Error, ObjectRef, RowPage, RowQuery, Structure};

use crate::backend::{RequestId, SessionId};
use crate::cell_filter::Unfit;
use crate::model::TabId;

/// How long the cursor stays on a row before its counts are asked for: a
/// row that is passed over asks for nothing.
pub const PAUSE: Duration = Duration::from_millis(300);

/// The most rows a count says. One that finds more says so and stops.
pub const MOST: u64 = 1_000;

/// How long one count may run: past it the rows are too many to look
/// through, as they are in a large table with no index on the key.
pub const WITHIN: Duration = Duration::from_secs(2);

/// How many keys are listed, and so counted, until the rest are asked for.
pub const LISTED: usize = 10;

/// Whether the rows that point at a row are listed and counted on
/// `dialect`.
pub fn listed(dialect: Dialect) -> bool {
    match dialect {
        Dialect::Postgres | Dialect::MySql | Dialect::Sqlite => true,
        // The app reads no foreign keys of a file, forward either.
        Dialect::DuckDb => false,
        // Its keys are not enforced, and a count is billed by what it
        // scans.
        Dialect::BigQuery => false,
        // It has no foreign keys.
        Dialect::ClickHouse => false,
    }
}

/// A foreign key that points at a row, as the rows that hold the row
/// through it: what its table is filtered by to show them.
#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    pub query: RowQuery,
}

impl Reference {
    /// The table that has the key.
    pub fn table(&self) -> &ObjectRef {
        &self.query.object
    }

    /// The key's columns.
    pub fn columns(&self) -> impl Iterator<Item = &str> {
        let filters = self.query.filters.iter();
        filters.map(|filter| filter.column.as_str())
    }

    /// Each of the key's columns and what it holds: what the table's filter
    /// bar is filled with. Not where the bar would read a value as another,
    /// or as no condition at all, and would show other rows.
    pub fn conditions(&self) -> Result<Vec<(String, String)>, Unfit> {
        let filters = self.query.filters.iter();
        filters
            .map(|filter| match filter.value.trim() {
                "" => Err(Unfit::Empty),
                kept if kept != filter.value => Err(Unfit::Spaces),
                kept => Ok((filter.column.clone(), kept.to_owned())),
            })
            .collect()
    }
}

/// The keys that point at the `row` of `page`, a page of the table
/// `structure` is of, in the structure's order. Not one whose columns hold a
/// NULL in the row, which nothing can point at. None at all for a row the
/// page does not hold: a new one.
pub fn pointing(
    dialect: Dialect,
    structure: &Structure,
    page: &RowPage,
    row: usize,
) -> Vec<Reference> {
    if !listed(dialect) {
        return Vec::new();
    }
    structure
        .referenced_by
        .iter()
        .filter_map(|key| {
            let query = crate::edit::pointing_at(page, key, &[row])?.pop()?;
            Some(Reference { query })
        })
        .collect()
}

/// What is known of how many rows hold the row through one key.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Count {
    /// Not asked yet.
    #[default]
    Unasked,
    Asked(RequestId),
    Rows(Counted),
    /// It ran for [`WITHIN`] and was stopped.
    Slow,
    /// The user may not read the table.
    Denied,
    /// It failed otherwise: the database's words.
    Failed(String),
}

impl Count {
    /// What the answer to a count comes to on `dialect`. One that was
    /// stopped, or whose session went, is to be asked again.
    pub fn answered(dialect: Dialect, result: Result<Counted, Error>) -> Self {
        match result {
            Ok(counted) => Self::Rows(counted),
            Err(Error::Timeout) => Self::Slow,
            Err(Error::Cancelled) => Self::Unasked,
            Err(error) if error.is_connection_lost() => Self::Unasked,
            Err(error) if is_denied(dialect, &error) => Self::Denied,
            Err(error) => Self::Failed(error.to_string()),
        }
    }
}

/// Whether `error` says that the user may not read a table, as `dialect`
/// says it.
fn is_denied(dialect: Dialect, error: &Error) -> bool {
    let Error::Query { code, named, .. } = error else {
        return false;
    };
    match dialect {
        Dialect::Postgres => code.as_deref() == Some("42501"),
        // Refused on the table, on a column of it, and on the database.
        Dialect::MySql => matches!(named.number, Some(1142 | 1143 | 1044)),
        // Neither has users, and nothing is counted on BigQuery or
        // ClickHouse.
        Dialect::Sqlite | Dialect::DuckDb | Dialect::BigQuery | Dialect::ClickHouse => false,
    }
}

/// Which row the keys were listed for: the tab, the answers its rows and
/// its structure came in, and the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub tab: TabId,
    pub rows: Option<RequestId>,
    pub structure: Option<RequestId>,
    pub row: usize,
}

/// The keys that point at the row the panel shows, and their counts.
#[derive(Debug)]
pub struct Pointed {
    pub at: At,
    /// The session the counts were asked on.
    pub session: SessionId,
    pub keys: Vec<(Reference, Count)>,
    /// When the counts are to be asked for, while the cursor rests.
    pub due: Option<Instant>,
}

impl Pointed {
    pub fn new(at: At, session: SessionId, keys: Vec<Reference>) -> Self {
        let keys = keys.into_iter().map(|key| (key, Count::Unasked)).collect();
        Self {
            at,
            session,
            keys,
            due: None,
        }
    }

    /// How many tables the keys are of.
    pub fn tables(&self) -> usize {
        let tables = self.keys.iter().map(|(key, _)| key.table());
        tables.collect::<std::collections::HashSet<_>>().len()
    }

    /// Gives up the counts that are out, to be asked again, and says which
    /// to cancel.
    pub fn give_up(&mut self) -> Vec<RequestId> {
        self.due = None;
        let mut out = Vec::new();
        for (_, count) in &mut self.keys {
            if let Count::Asked(request) = *count {
                out.push(request);
                *count = Count::Unasked;
            }
        }
        out
    }

    /// Takes the answer to `request`, where it was one of these.
    pub fn answer(&mut self, request: RequestId, count: Count) -> bool {
        let mut counts = self.keys.iter_mut().map(|(_, count)| count);
        let asked = counts.find(|count| **count == Count::Asked(request));
        asked.map(|asked| *asked = count).is_some()
    }
}

/// The row panel's section of a connection's tab.
#[derive(Debug, Default)]
pub struct References {
    /// Whether the section is open, for every table of the connection.
    /// Nothing is counted while it is not.
    pub open: bool,
    /// The tab that lists every key, not the first [`LISTED`].
    pub every: Option<TabId>,
    /// Give the section's first line the keyboard on the next frame.
    pub focus: bool,
    /// The row the panel shows, where it is one of a table's page.
    pub row: Option<Pointed>,
}

impl References {
    /// How many of `keys` keys the tab `id` lists.
    pub fn shown(&self, id: TabId, keys: usize) -> usize {
        if self.every == Some(id) {
            keys
        } else {
            keys.min(LISTED)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tabletist_db::{ReferencingKey, Value};

    fn reads(reference: &Reference) -> (String, Vec<(String, String)>) {
        (
            reference.table().name.clone(),
            reference.conditions().unwrap(),
        )
    }

    fn pair(column: &str, value: &str) -> (String, String) {
        (column.into(), value.into())
    }

    /// A table that points at itself lists its own key.
    #[test]
    fn a_table_points_at_itself() {
        let structure = crate::fixtures::genres_structure();
        let page = crate::fixtures::genres_page();
        let keys = pointing(Dialect::Sqlite, &structure, &page, 0);
        let said: Vec<_> = keys.iter().map(reads).collect();
        assert_eq!(said, [("genres".into(), vec![pair("parent_id", "1")])]);
    }

    /// Two keys of one table, one to the primary key and one of two columns
    /// to a unique pair: each is listed, by the columns it points at.
    #[test]
    fn each_key_takes_the_columns_it_points_at() {
        let mut structure = crate::fixtures::publishers_structure();
        let page = crate::fixtures::publishers_page();
        structure.referenced_by.truncate(1);
        structure.referenced_by.push(ReferencingKey {
            columns: vec!["house".into(), "house_name".into()],
            ref_columns: vec!["id".into(), "name".into()],
            ..structure.referenced_by[0].clone()
        });
        let keys = pointing(Dialect::Postgres, &structure, &page, 1);
        let id = "9100000000000000004";
        assert_eq!(
            keys.iter().map(reads).collect::<Vec<_>>(),
            [
                ("book_covers".into(), vec![pair("publisher_id", id)]),
                (
                    "book_covers".into(),
                    vec![pair("house", id), pair("house_name", "Harbor Press")]
                ),
            ]
        );
        let session = SessionId(1);
        let at = At {
            tab: TabId(1),
            rows: None,
            structure: None,
            row: 1,
        };
        assert_eq!(Pointed::new(at, session, keys).tables(), 1);
    }

    #[test]
    fn a_null_and_a_new_row_are_pointed_at_by_nothing() {
        let mut structure = crate::fixtures::publishers_structure();
        let mut page = crate::fixtures::publishers_page();
        structure.referenced_by[0].ref_columns = vec!["name".into()];
        page.rows[0][1] = Value::Null;
        let names = |row| {
            let keys = pointing(Dialect::Sqlite, &structure, &page, row);
            keys.iter()
                .map(|key| key.table().name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(0), ["books", "book_reviews"]);
        assert_eq!(names(1), ["book_covers", "books", "book_reviews"]);
        let new = crate::edit::new_row(1);
        assert!(names(new).is_empty());
    }

    #[test]
    fn nothing_is_listed_where_nothing_is_counted() {
        let structure = crate::fixtures::publishers_structure();
        let page = crate::fixtures::publishers_page();
        for dialect in [Dialect::DuckDb, Dialect::BigQuery] {
            assert!(pointing(dialect, &structure, &page, 0).is_empty());
        }
    }

    /// What the filter bar would trim, or read as no condition, is never
    /// put there: it would show other rows than the count's.
    #[test]
    fn a_value_the_bar_cannot_hold_is_refused() {
        let mut structure = crate::fixtures::publishers_structure();
        let mut page = crate::fixtures::publishers_page();
        structure.referenced_by[0].ref_columns = vec!["name".into()];
        for (value, unfit) in [("", Unfit::Empty), (" Harbor", Unfit::Spaces)] {
            page.rows[0][1] = Value::Text(value.into());
            let keys = pointing(Dialect::Sqlite, &structure, &page, 0);
            assert_eq!(keys[0].conditions(), Err(unfit));
            assert_eq!(keys[0].query.filters[0].value, value);
        }
    }

    #[test]
    fn an_answer_says_why_there_is_no_number() {
        let error = |code: &str, number| Error::Query {
            code: Some(code.into()),
            message: "no".into(),
            detail: None,
            hint: None,
            named: Box::new(tabletist_db::Named {
                number,
                ..tabletist_db::Named::default()
            }),
        };
        let said = |dialect, error| Count::answered(dialect, Err(error));
        assert_eq!(said(Dialect::Postgres, error("42501", None)), Count::Denied);
        assert_eq!(
            said(Dialect::MySql, error("42000", Some(1142))),
            Count::Denied
        );
        assert_eq!(
            said(Dialect::MySql, error("42000", Some(1064))),
            Count::Failed("no".into())
        );
        assert_eq!(said(Dialect::Sqlite, Error::Timeout), Count::Slow);
        assert_eq!(said(Dialect::Sqlite, Error::Cancelled), Count::Unasked);
    }
}
