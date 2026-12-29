//! The library as the desktop works on it: a query open in an editor, the
//! form that saves or edits one, the run form, and the publish review with
//! the receipt its preview leaves.
//!
//! No value typed into a form is kept past the form: none is saved, none
//! goes into the history.

use tabletist_access::contract::{Bound, Given, ParamType, Parameter};
use tabletist_db::Dialect;

use super::Query;
use crate::approvals::{Column, Guards, Level, Limits, Publication};
use crate::connections::ConnectionId;
use crate::connections::target::Target;
use crate::model::TabId;

/// The dialect's key, as a publication records it.
pub fn dialect_key(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Postgres => "postgres",
        Dialect::MySql => "mysql",
        Dialect::Sqlite => "sqlite",
        Dialect::BigQuery => "bigquery",
        Dialect::DuckDb => "duckdb",
        Dialect::ClickHouse => "clickhouse",
    }
}

/// Whether `dialect` writes `$n`, whose slots are fixed by the number.
pub fn numbered(dialect: Dialect) -> bool {
    match dialect {
        Dialect::Postgres => true,
        Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb
        | Dialect::ClickHouse => false,
    }
}

/// The parameters and slots `sql` takes, made from its placeholders: one
/// parameter per `$n`, or one per `?`, each `text` and not nullable, named
/// `param1`, `param2`… `None` where the statement does not read
/// (refused as `check_read` refuses it), with the refusal.
pub fn params_from(dialect: Dialect, sql: &str) -> Result<(Vec<Parameter>, Vec<usize>), String> {
    let found =
        tabletist_db::agent::placeholders(dialect, sql).map_err(|refusal| refusal.to_string())?;
    let parameters = (1..=found.count)
        .map(|number| Parameter {
            name: format!("param{number}"),
            kind: ParamType::Text,
            description: String::new(),
            nullable: false,
            choices: None,
        })
        .collect();
    Ok((parameters, (0..found.count).collect()))
}

/// A query open in an SQL tab: the tab's text is its SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryLink {
    /// The entry as the library last read it: what a save compares with.
    pub base: Query,
    /// What Validate or a save said last, on its own line.
    pub said: Option<String>,
}

impl QueryLink {
    /// The draft as the tab holds it now.
    pub fn draft(&self, sql: &str) -> Query {
        Query {
            sql: sql.to_owned(),
            ..self.base.clone()
        }
    }
}

/// What the details form is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailsFor {
    /// Save as query from an editor: its tab and statement.
    SaveAs { tab: TabId, sql: String },
    /// The name, title, description and parameters of a saved query, open
    /// in `tab`, whose SQL the tab holds.
    Edit { tab: TabId },
    /// Duplicate of `of`.
    Duplicate { of: Box<Query> },
}

/// One parameter as the form edits it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamRow {
    pub name: String,
    pub kind: ParamType,
    pub nullable: bool,
    pub description: String,
    /// The values a text parameter may have, as the library holds them:
    /// shown, never edited by the form, and kept through a rename.
    pub choices: Option<Vec<String>>,
}

impl ParamRow {
    pub fn of(parameter: &Parameter) -> Self {
        Self {
            name: parameter.name.clone(),
            kind: parameter.kind.clone(),
            nullable: parameter.nullable,
            description: parameter.description.clone(),
            choices: parameter.choices.clone(),
        }
    }

    /// A new parameter: text, not nullable, named `name`.
    pub fn new(name: String) -> Self {
        Self {
            name,
            kind: ParamType::Text,
            nullable: false,
            description: String::new(),
            choices: None,
        }
    }

    pub fn parameter(&self) -> Parameter {
        Parameter {
            name: self.name.trim().to_owned(),
            kind: self.kind.clone(),
            description: self.description.clone(),
            nullable: self.nullable,
            choices: self.choices.clone(),
        }
    }
}

/// The first of `param1`, `param2`… that no row is named.
fn free_name(rows: &[ParamRow]) -> String {
    (1..)
        .map(|number| format!("param{number}"))
        .find(|name| rows.iter().all(|row| row.name.trim() != name))
        .unwrap_or_default()
}

/// The parameters and slots of a draft whose statement's placeholders
/// changed in number, `found` being what the statement makes alone.
///
/// Where `$n` fixes the slots, a parameter per number: the draft's as far
/// as they go, `found`'s after. Where `?` stands for a value, every
/// parameter of the draft is kept with what it says, and each placeholder
/// keeps the parameter it named as far as they go; one added names a new
/// parameter of its own. A parameter no placeholder names any more stays,
/// for the form to show it unused until it is removed or named again.
pub fn refit(
    dialect: Dialect,
    draft: (&[Parameter], &[usize]),
    found: (&[Parameter], &[usize]),
) -> (Vec<ParamRow>, Vec<usize>) {
    let (parameters, slots) = draft;
    let (made, placeholders) = found;
    let mut rows: Vec<ParamRow> = parameters.iter().map(ParamRow::of).collect();
    match numbered(dialect) {
        true => {
            rows.truncate(made.len());
            rows.extend(made.iter().skip(rows.len()).map(ParamRow::of));
            (rows, placeholders.to_vec())
        }
        false => {
            let mut kept: Vec<usize> = slots
                .iter()
                .copied()
                .take(placeholders.len())
                .filter(|index| *index < rows.len())
                .collect();
            while kept.len() < placeholders.len() {
                rows.push(ParamRow::new(free_name(&rows)));
                kept.push(rows.len() - 1);
            }
            (rows, kept)
        }
    }
}

/// The form that saves a query, or edits what is not its SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryDetails {
    /// This form's own id, never another's: an answer sent for a form is
    /// taken only while that form is the one open.
    pub form: u64,
    pub tab: crate::model::ConnTabId,
    pub connection: ConnectionId,
    pub database: Option<String>,
    pub dialect: Dialect,
    pub purpose: DetailsFor,
    pub name: String,
    pub title: String,
    pub description: String,
    pub params: Vec<ParamRow>,
    /// The parameter each placeholder names, in order: editable where
    /// `?` stands for a value, fixed on `$n`.
    pub slots: Vec<usize>,
    pub message: Option<String>,
}

impl QueryDetails {
    /// Whether parameters may be added and taken out and each
    /// placeholder pointed at any of them: where `?` stands for a value
    /// and the statement has one. On `$n` the number is the parameter.
    pub fn remappable(&self) -> bool {
        !numbered(self.dialect) && !self.slots.is_empty()
    }

    /// Whether another parameter fits the contract's count.
    pub fn may_add(&self) -> bool {
        self.remappable() && self.params.len() < tabletist_access::contract::MAX_PARAMETERS
    }

    /// The parameters no placeholder names, in order.
    pub fn unused(&self) -> Vec<usize> {
        (0..self.params.len())
            .filter(|index| !self.slots.contains(index))
            .collect()
    }

    /// Adds a text parameter under the first free `paramN`, unused until
    /// a placeholder is pointed at it. Its index, or `None` where none
    /// may be added.
    pub fn add_param(&mut self) -> Option<usize> {
        if !self.may_add() {
            return None;
        }
        self.params.push(ParamRow::new(free_name(&self.params)));
        Some(self.params.len() - 1)
    }

    /// Takes out parameter `index` where no placeholder names it: the
    /// placeholders naming later ones follow them down. False, and
    /// nothing changed, where one names it.
    pub fn remove_param(&mut self, index: usize) -> bool {
        if index >= self.params.len() || self.slots.contains(&index) {
            return false;
        }
        self.params.remove(index);
        for slot in &mut self.slots {
            if *slot > index {
                *slot -= 1;
            }
        }
        true
    }
}

/// One value of the run form, as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldValue {
    pub text: String,
    /// Null, where the parameter may be: the text is then not sent.
    pub null: bool,
}

impl FieldValue {
    /// The form's values as it opens: empty, but a Boolean's, which is
    /// unticked, `false`, as its box shows it.
    pub fn fresh(parameters: &[tabletist_access::contract::Parameter]) -> Vec<Self> {
        parameters
            .iter()
            .map(|parameter| Self {
                text: match parameter.kind {
                    tabletist_access::contract::ParamType::Boolean => "false".into(),
                    _ => String::new(),
                },
                null: false,
            })
            .collect()
    }

    pub fn given(&self) -> Given {
        match self.null {
            true => Given::Json(serde_json::Value::Null),
            false => Given::Text(self.text.clone()),
        }
    }
}

/// The values a form holds, read against `query`'s contract.
pub fn bind(
    query: &Query,
    values: &[FieldValue],
) -> Result<Vec<tabletist_db::agent::Param>, String> {
    let given: Vec<(String, Given)> = query
        .parameters
        .iter()
        .zip(values)
        .map(|(parameter, value)| (parameter.name.clone(), value.given()))
        .collect();
    tabletist_access::contract::bind(&query.parameters, &query.slots, &given)
        .map(|bound| bound.into_iter().map(Bound::param).collect())
        .map_err(|problem| problem.to_string())
}

/// What a run showed: the columns and rows as text, and whether more were
/// cut.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
}

/// What a form's run is doing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Running {
    #[default]
    Idle,
    /// Asked, under this request.
    Asked(u64),
    Shown(Shown),
    Failed(String),
}

/// The run form of a query: a draft in a tab, run on the library's own
/// session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunForm {
    pub tab: crate::model::ConnTabId,
    pub connection: ConnectionId,
    /// The draft as it was when the form opened.
    pub query: Query,
    /// "draft", or the publication's revision, for the history.
    pub revision: Option<u64>,
    pub values: Vec<FieldValue>,
    pub problem: Option<String>,
    pub running: Running,
}

/// What a preview ran with, kept to be used once by Publish: the draft's
/// exact content, the connection as programs get it, and the columns it
/// returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub query: Query,
    pub target: Target,
    pub guards: Guards,
    pub limits: Limits,
    pub level: Level,
    pub columns: Vec<Column>,
    /// A Files connection's attachments programs reach now, by name.
    pub attached: Vec<String>,
}

/// The publish review of a query open in a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishReview {
    pub tab: crate::model::ConnTabId,
    pub editor: TabId,
    pub connection: ConnectionId,
    /// The draft as the review opened on it.
    pub query: Query,
    /// The connection's dialect: what its placeholders say.
    pub dialect: Dialect,
    /// What programs get of the connection now, in words.
    pub level: Level,
    pub target_words: String,
    pub limits: Limits,
    pub hidden: String,
    pub masked: String,
    /// The publication in force, where the query has one.
    pub published: Option<Box<Publication>>,
    pub values: Vec<FieldValue>,
    pub problem: Option<String>,
    pub running: Running,
    /// The preview's receipt: Publish takes it, once. Set only by a
    /// preview whose every column has a plain name.
    pub receipt: Option<Box<Receipt>>,
    /// The receipt the preview is running for, until it answers.
    pub pending: Option<Box<Receipt>>,
    /// What the review showed when it opened: the target, guards, limits
    /// and level a preview and a publish must still find.
    pub shown: Box<Receipt>,
}

/// Whether `label` names a column as a program can use it: a plain name,
/// not an expression's text.
pub fn plain_label(label: &str) -> bool {
    let mut chars = label.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|next| next.is_ascii_alphanumeric() || next == '_')
}

/// Whether the draft is not what `publication` publishes: its name,
/// words, parameters or SQL.
pub fn changed_since(query: &Query, publication: &Publication) -> bool {
    query.name != publication.name
        || query.title != publication.title
        || query.description != publication.description
        || query.parameters != publication.parameters
        || query.slots != publication.slots
        || query.sql != publication.sql
}

/// The history's line for a run of `name`: never the statement, never a
/// value.
pub fn history_line(name: &str, revision: Option<u64>) -> String {
    match revision {
        Some(revision) => format!("-- query {name} (revision {revision})"),
        None => format!("-- query {name} (draft)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_come_from_the_placeholders() {
        let (params, slots) = params_from(
            Dialect::Postgres,
            "SELECT * FROM orders WHERE id = $1 OR id = $2",
        )
        .unwrap();
        assert_eq!(params.len(), 2);
        assert_eq!(params[1].name, "param2");
        assert_eq!(slots, [0, 1]);
        let (params, slots) = params_from(
            Dialect::Sqlite,
            "SELECT * FROM books WHERE price > ? AND price < ?",
        )
        .unwrap();
        assert_eq!((params.len(), slots), (2, vec![0, 1]));
        assert!(params_from(Dialect::Sqlite, "DELETE FROM books").is_err());
        assert!(params_from(Dialect::Sqlite, "SELECT * FROM books WHERE id = :id").is_err());
    }

    fn parameter(name: &str) -> Parameter {
        Parameter {
            name: name.into(),
            kind: ParamType::Date,
            description: format!("{name}, said"),
            nullable: false,
            choices: None,
        }
    }

    fn form(dialect: Dialect, params: &[&str], slots: &[usize]) -> QueryDetails {
        QueryDetails {
            form: 1,
            tab: crate::model::ConnTabId(1),
            connection: ConnectionId("conn".into()),
            database: None,
            dialect,
            purpose: DetailsFor::Edit { tab: TabId(1) },
            name: "q".into(),
            title: String::new(),
            description: String::new(),
            params: params
                .iter()
                .map(|name| ParamRow::of(&parameter(name)))
                .collect(),
            slots: slots.to_vec(),
            message: None,
        }
    }

    #[test]
    fn a_parameter_is_added_and_only_an_unused_one_removed() {
        let mut details = form(Dialect::Sqlite, &["month"], &[0, 0]);
        assert!(details.remappable());
        assert_eq!(details.unused(), Vec::<usize>::new());
        assert_eq!(details.add_param(), Some(1));
        assert_eq!(details.params[1].name, "param1");
        assert_eq!(details.unused(), [1]);
        // Named by a placeholder: kept.
        assert!(!details.remove_param(0));
        details.slots[1] = 1;
        assert!(!details.remove_param(1));
        assert!(details.unused().is_empty());
        // The first unused, taken out: the placeholders after follow.
        let mut details = form(Dialect::Sqlite, &["a", "b", "c"], &[2, 2]);
        assert_eq!(details.unused(), [0, 1]);
        assert!(details.remove_param(0));
        assert_eq!(details.slots, [1, 1]);
        assert!(details.remove_param(0));
        assert_eq!(details.slots, [0, 0]);
        assert_eq!(details.params[0].name, "c");
        // `$n` is its parameter: nothing added there, nor where the
        // statement has no placeholder.
        assert_eq!(form(Dialect::Postgres, &["a"], &[0]).add_param(), None);
        assert_eq!(form(Dialect::Sqlite, &[], &[]).add_param(), None);
    }

    #[test]
    fn a_statement_whose_placeholders_changed_keeps_what_each_named() {
        let month = [parameter("month")];
        // A third `?`: a parameter of its own; the two keep the month.
        let (made, slots) = params_from(Dialect::Sqlite, "SELECT ? , ?, ?").unwrap();
        let (rows, kept) = refit(Dialect::Sqlite, (&month, &[0, 0]), (&made, &slots));
        assert_eq!(kept, [0, 0, 1]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].description, "month, said");
        assert_eq!(rows[1].name, "param1");
        // One taken out: the month stays named; a parameter no longer
        // named stays, for the form to show it.
        let two = [parameter("month"), parameter("until")];
        let (made, slots) = params_from(Dialect::Sqlite, "SELECT ?").unwrap();
        let (rows, kept) = refit(Dialect::Sqlite, (&two, &[0, 1]), (&made, &slots));
        assert_eq!((rows.len(), kept), (2, vec![0]));
        // `$n`: a parameter per number.
        let (made, slots) = params_from(Dialect::Postgres, "SELECT $1, $2").unwrap();
        let (rows, kept) = refit(Dialect::Postgres, (&month, &[0]), (&made, &slots));
        assert_eq!(kept, [0, 1]);
        assert_eq!(rows[0].name, "month");
        assert_eq!(rows[1].name, "param2");
    }

    #[test]
    fn a_label_is_plain_or_not() {
        assert!(plain_label("revenue"));
        assert!(plain_label("_n2"));
        assert!(!plain_label("sum(total)"));
        assert!(!plain_label("?column?"));
        assert!(!plain_label(""));
        assert!(!plain_label("2x"));
    }

    #[test]
    fn the_history_names_the_query_and_never_its_sql() {
        assert_eq!(
            history_line("monthly_revenue", None),
            "-- query monthly_revenue (draft)"
        );
        assert_eq!(
            history_line("monthly_revenue", Some(3)),
            "-- query monthly_revenue (revision 3)"
        );
    }

    #[test]
    fn values_are_read_as_the_service_reads_them() {
        let mut query = Query::new(
            "conn",
            "orders_since",
            "SELECT * FROM orders WHERE placed_at >= $1",
        );
        query.parameters = vec![Parameter {
            name: "since".into(),
            kind: ParamType::Date,
            description: String::new(),
            nullable: false,
            choices: None,
        }];
        query.slots = vec![0];
        let value = |text: &str| FieldValue {
            text: text.into(),
            null: false,
        };
        assert_eq!(
            bind(&query, &[value("2026-12-01")]),
            Ok(vec![tabletist_db::agent::Param::Date("2026-12-01".into())])
        );
        let refused = bind(&query, &[value("2026-02-30")]).unwrap_err();
        assert!(refused.contains("since") && !refused.contains("2026-02-30"));
        assert!(
            bind(
                &query,
                &[FieldValue {
                    text: String::new(),
                    null: true
                }]
            )
            .is_err()
        );
    }
}
