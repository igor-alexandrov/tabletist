# Deleting a SQL result's rows, slice 1: where a result's rows come from

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `tabletist-db` and the backend can say which table a SQL editor's result was read from, whether its statement is one `SELECT` from one table, and whether the result shows that table's key as stored. Nothing is visible yet.

**Architecture:** Each driver records the table every result column was read from (`TableOrigin`) in `StatementOutcome::Rows::tables`, from metadata the statement already carries: PostgreSQL's table OID from the prepare, MySQL's column definitions, SQLite's column metadata through `tabletist-sqlite-ffi`. A new `sql::shape` module reads the statement's text with `sqlparser` (`one_table`, `key_shown`, `names_table`). `Connection::result_table` names an origin and says its kind, and the backend's `DescribeResultTable` command answers it with the table's structure. Slice 2 (the app) uses all three.

**Tech Stack:** Rust 2024, tokio-postgres 0.7.18, mysql_async / mysql_common 0.37, rusqlite 0.41 with `tabletist-sqlite-ffi`, sqlparser 0.63.

**Spec:** `docs/superpowers/specs/2026-12-08-sql-result-deleting-design.md` ("Where the table comes from", "The statement's shape", Slices 1).

---

## Before you start

- Run every command from the repository root.
- The database integration tests need servers (`AGENTS.md`, "Checks"):
  `docker compose up -d --build --wait postgres mysql`, then pass
  `TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@localhost:55432/tabletist`
  and `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist`.
  Without them those tests print "skipped" and pass, which proves nothing:
  run them with the servers. MariaDB: `docker compose up -d --wait mariadb` and
  `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53307/tabletist`.
- Commits are signed through 1Password. If signing fails, unlock 1Password
  and commit again; never commit unsigned.
- Never use an em dash in code comments, docs or commit messages.

## Files

| File | What changes |
|---|---|
| `crates/tabletist-db/src/script.rs` | `TableOrigin`, `ResultTable`, `StatementOutcome::Rows::tables`, `StatementOutcome::table_of` |
| `crates/tabletist-db/src/lib.rs` | re-exports; `Connection::result_table` |
| `crates/tabletist-db/src/pg/script.rs` | `table_origins`, `rows_outcome` takes them |
| `crates/tabletist-db/src/pg.rs` | `Conn::result_table` |
| `crates/tabletist-db/src/mysql.rs` | `table_origins`, `Conn::result_table` |
| `crates/tabletist-db/src/mysql/script.rs`, `mysql/script/one.rs` | fill `tables` |
| `crates/tabletist-db/src/sqlite.rs` | `checked_columns`, `table_origins`, `Conn::result_table` |
| `crates/tabletist-db/src/agent.rs` | `on_a_deep_stack` becomes `pub(crate)` |
| `crates/tabletist-db/src/sql.rs`, new `crates/tabletist-db/src/sql/shape.rs` | `one_table`, `key_shown`, `names_table` |
| `crates/tabletist-db/tests/postgres.rs`, `mysql.rs`, `sqlite.rs` | origin and `result_table` tests |
| `crates/tabletist-core/src/backend.rs` | `Command::DescribeResultTable`, `Event::ResultTable` |
| every other `StatementOutcome::Rows { ... }` the compiler names | `tables: Vec::new()` |

---

### Task 1: `TableOrigin` and `StatementOutcome::Rows::tables`

**Files:**
- Modify: `crates/tabletist-db/src/script.rs`
- Modify: `crates/tabletist-db/src/lib.rs:68-70`
- Modify: every construction of `StatementOutcome::Rows` the compiler names

- [ ] **Step 1: Write the failing test**

Append to `crates/tabletist-db/src/script.rs`:

```rust
#[cfg(test)]
mod origin_tests {
    use super::*;
    use crate::{ColumnMeta, ObjectRef, ValueKind};

    fn column(name: &str) -> ColumnMeta {
        ColumnMeta {
            name: name.into(),
            type_name: String::new(),
            kind: ValueKind::Other,
        }
    }

    #[test]
    fn a_column_says_its_table_only_where_the_database_said_it() {
        let users = TableOrigin::Named(ObjectRef::new("main", "users"));
        let rows = StatementOutcome::Rows {
            columns: vec![column("id"), column("next")],
            rows: Vec::new(),
            truncated: false,
            tables: vec![Some(users.clone()), None],
        };
        assert_eq!(rows.table_of(0), Some(&users));
        assert_eq!(rows.table_of(1), None);
        assert_eq!(rows.table_of(2), None);
        // An outcome that does not know says nothing of any column.
        let unknown = StatementOutcome::Rows {
            columns: vec![column("id")],
            rows: Vec::new(),
            truncated: false,
            tables: Vec::new(),
        };
        assert_eq!(unknown.table_of(0), None);
        assert_eq!(StatementOutcome::Cancelled.table_of(0), None);
    }
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test --locked -p tabletist-db --lib origin_tests`
Expected: compile error, `TableOrigin` not found and `Rows` has no field `tables`.

- [ ] **Step 3: Add the type, the field and the method**

In `crates/tabletist-db/src/script.rs`, change the `use` line to

```rust
use crate::{ColumnMeta, Error, ObjectKind, ObjectRef, Result, Value};
```

Add after `StatementResult`:

```rust
/// The table a result column was read from, as the database said of the
/// statement. What deleting a SQL editor's result's rows starts from: the
/// statement's text names a table only as the session read the name then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableOrigin {
    /// PostgreSQL: the relation's OID (`RowDescription`).
    Oid(u32),
    /// MySQL, MariaDB and SQLite: the table by its database (or attached
    /// database) and its name.
    Named(ObjectRef),
}

/// The table a [`TableOrigin`] names, with its kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultTable {
    pub object: ObjectRef,
    pub kind: ObjectKind,
    /// A table a save does not write: a PostgreSQL temporary table, a
    /// MySQL `TEMPORARY` one (no catalog lists it), a table of a SQLite
    /// database other than `main`.
    pub apart: bool,
}
```

In `StatementOutcome::Rows`, after `truncated: bool,`:

```rust
        /// Each column's table, where the database said: empty, or as long
        /// as `columns`. Ask [`StatementOutcome::table_of`].
        tables: Vec<Option<TableOrigin>>,
```

After the enum:

```rust
impl StatementOutcome {
    /// The table the result column `column` was read from, where the
    /// database said. `None` for an expression's column, for an outcome
    /// that does not know, and for every outcome without rows.
    pub fn table_of(&self, column: usize) -> Option<&TableOrigin> {
        match self {
            Self::Rows { tables, .. } => tables.get(column)?.as_ref(),
            Self::Done { .. } | Self::Error { .. } | Self::Cancelled => None,
        }
    }
}
```

In `crates/tabletist-db/src/lib.rs`, the `pub use script::{...}` becomes:

```rust
pub use script::{
    ResultTable, ScriptEnd, ScriptMode, ScriptOutcome, StatementOutcome, StatementResult,
    StopFlag, TableOrigin,
};
```

- [ ] **Step 4: Give every other construction an empty `tables`**

Run: `cargo check --locked --workspace --all-targets 2>&1 | grep -E "^(error|  -->)"`

For each `error[E0063]: missing field 'tables'`, add `tables: Vec::new(),`
after `truncated` in that literal. For each `error[E0027]: pattern does
not mention field 'tables'`, add `..` to that pattern (or `tables: _` where
the pattern already lists every other field by name and `..` would hide a
later field on purpose; follow the comment there if there is one). The
drivers get real values in Tasks 2 to 4; until then they say nothing.
Expect constructions in `bigquery.rs`, `duck.rs`, `pg/script.rs`,
`mysql/script.rs`, `mysql/script/one.rs`, `sqlite.rs`, `agent/run.rs`,
the `tests/*.rs` of `tabletist-db`, `tabletist-core`'s `backend.rs`,
`fixtures.rs` and `model.rs`, and `src/` (`shots.rs`, `promo/server.rs`,
`app.rs`, `ui/*`). Repeat until `cargo check` is clean.

- [ ] **Step 5: Run the tests**

Run: `cargo test --locked -p tabletist-db --lib origin_tests`
Expected: PASS.

Run: `cargo test --locked --workspace --all-targets`
Expected: PASS (nothing reads `tables` yet).

- [ ] **Step 6: Commit**

```bash
git add -A crates src
git commit -m "Say which table each result column was read from, where known"
```

---

### Task 2: PostgreSQL fills `tables` from the prepare

**Files:**
- Modify: `crates/tabletist-db/src/pg/script.rs:985-1007` (`rows_outcome`), `:1181`, `:1326-1348`
- Test: `crates/tabletist-db/tests/postgres.rs`

- [ ] **Step 1: Write the failing test**

Append to `crates/tabletist-db/tests/postgres.rs` (it already has `run`,
`connect`, `ScriptOutcome` and `StatementOutcome` in scope; add
`TableOrigin` to the `use tabletist_db::{...}` line):

```rust
/// The rows of the last statement of `outcome`.
fn last_rows(outcome: &ScriptOutcome) -> &StatementOutcome {
    &outcome.results.last().expect("a statement ran").outcome
}

#[tokio::test]
async fn a_results_columns_say_the_table_they_were_read_from() {
    let Some(connection) = connect().await else {
        return;
    };
    let outcome = run(
        &connection,
        "SELECT id, email AS mail, id + 1 AS next FROM users ORDER BY id",
        10,
    )
    .await
    .unwrap();
    let rows = last_rows(&outcome);
    let Some(TableOrigin::Oid(users)) = rows.table_of(0).cloned() else {
        panic!("a column of users says its table: {rows:?}");
    };
    assert_eq!(rows.table_of(1), Some(&TableOrigin::Oid(users)), "through an alias");
    assert_eq!(rows.table_of(2), None, "an expression");
    // A run that writes reads its rows another way (no cursor), and says
    // the same. `write` is the file's helper for a `ScriptMode::Write` run.
    let Some(writable) = connect_as(Access::Writable).await else {
        return;
    };
    let outcome = write(&writable, "SELECT id FROM users", 10).await.unwrap();
    assert_eq!(last_rows(&outcome).table_of(0), Some(&TableOrigin::Oid(users)));
}

#[tokio::test]
async fn a_table_found_through_the_runs_own_search_path_is_the_one_read() {
    let Some(connection) = connect().await else {
        return;
    };
    // The run's SET is rolled back with it: afterwards `invoices` names
    // nothing. The OID still says which table was read.
    let outcome = run(
        &connection,
        "SET search_path = billing; SELECT * FROM invoices",
        10,
    )
    .await
    .unwrap();
    let Some(TableOrigin::Oid(_)) = last_rows(&outcome).table_of(0) else {
        panic!("billing.invoices is named by its OID: {outcome:?}");
    };
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@localhost:55432/tabletist cargo test --locked -p tabletist-db --test postgres results_columns_say -- --nocapture`
Expected: FAIL, "a column of users says its table".

- [ ] **Step 3: Read the OIDs and pass them on**

In `crates/tabletist-db/src/pg/script.rs`, add `TableOrigin` to the
`use crate::{...}` line, and add beside `rows_outcome`:

```rust
/// Each result column's table, as the server said of the prepared
/// statement (`RowDescription`'s table OID). None for an expression's
/// column: tokio-postgres reads its 0 as `None`.
fn table_origins(prepared: &tokio_postgres::Statement) -> Vec<Option<TableOrigin>> {
    prepared
        .columns()
        .iter()
        .map(|column| column.table_oid().map(TableOrigin::Oid))
        .collect()
}
```

`rows_outcome` takes them:

```rust
fn rows_outcome(
    columns: Vec<ColumnMeta>,
    tables: Vec<Option<TableOrigin>>,
    kept: &[tokio_postgres::SimpleQueryRow],
    limit: usize,
) -> StatementOutcome {
    let rows: Result<Vec<_>> = kept.iter().map(|row| row_values(row, &columns)).collect();
    match rows {
        Ok(mut rows) => {
            let truncated = rows.len() > limit;
            rows.truncate(limit);
            StatementOutcome::Rows {
                columns,
                rows,
                truncated,
                tables,
            }
        }
        Err(error) => StatementOutcome::Error {
            error,
            position: None,
        },
    }
}
```

In `run_statement`, right after `let columns = column_metas(&prepared);`
(line 1084), add `let tables = table_origins(&prepared);`, and the call at
line 1181 becomes `rows_outcome(columns, tables, &kept, limit)`.

In `cursor_outcome`, right after `let columns = column_metas(&prepared);`
(line 1326, before `drop(prepared)`), add
`let tables = table_origins(&prepared);`, and the call at line 1348
becomes `rows_outcome(columns, tables, &kept, limit)`.

`plan_outcome` (an `EXPLAIN`'s rows) keeps `tables: Vec::new()`: a plan's
rows are no table's.

- [ ] **Step 4: Run the tests**

Run: `TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@localhost:55432/tabletist cargo test --locked -p tabletist-db --test postgres`
Expected: PASS, the two new tests included.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db/src/pg/script.rs crates/tabletist-db/tests/postgres.rs
git commit -m "Say which PostgreSQL relation each result column was read from"
```

---

### Task 3: MySQL and MariaDB fill `tables` from the column definitions

**Files:**
- Modify: `crates/tabletist-db/src/mysql.rs` (beside `column_metas`, line ~1927)
- Modify: `crates/tabletist-db/src/mysql/script.rs:1199-1233`
- Modify: `crates/tabletist-db/src/mysql/script/one.rs:343-374`
- Test: `crates/tabletist-db/tests/mysql.rs`

- [ ] **Step 1: Write the failing test**

Append to `crates/tabletist-db/tests/mysql.rs` (add `ObjectRef`,
`StatementOutcome` and `TableOrigin` to its `use tabletist_db::{...}` line
if they are not there):

```rust
fn last_rows(outcome: &ScriptOutcome) -> &StatementOutcome {
    &outcome.results.last().expect("a statement ran").outcome
}

#[tokio::test]
async fn a_results_columns_say_the_table_they_were_read_from() {
    let Some(connection) = connect().await else {
        return;
    };
    let outcome = run(
        &connection,
        "SELECT id, email AS mail, id + 1 AS next FROM users ORDER BY id",
        10,
    )
    .await
    .unwrap();
    let rows = last_rows(&outcome);
    let Some(TableOrigin::Named(users)) = rows.table_of(0).cloned() else {
        panic!("a column of users says its table: {rows:?}");
    };
    assert_eq!(users.name, "users");
    assert!(!users.schema.is_empty(), "with its database");
    assert_eq!(rows.table_of(1), Some(&TableOrigin::Named(users)), "through an alias");
    assert_eq!(rows.table_of(2), None, "an expression");
    // Another database's table, by its own database.
    let outcome = run(&connection, "SELECT * FROM billing.invoices", 10)
        .await
        .unwrap();
    assert_eq!(
        last_rows(&outcome).table_of(0),
        Some(&TableOrigin::Named(ObjectRef::new("billing", "invoices")))
    );
    // A view's column names the view or its table, as the server does:
    // slice 2 refuses both (a view, or a table the FROM does not name).
    let outcome = run(&connection, "SELECT id FROM active_users", 10)
        .await
        .unwrap();
    let named = last_rows(&outcome).table_of(0).cloned();
    assert!(
        matches!(&named, Some(TableOrigin::Named(object)) if object.name == "active_users" || object.name == "users"),
        "{named:?}"
    );
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist cargo test --locked -p tabletist-db --test mysql results_columns_say`
Expected: FAIL, "a column of users says its table".

- [ ] **Step 3: Read the definitions and pass them on**

In `crates/tabletist-db/src/mysql.rs`, beside `column_metas`:

```rust
/// Each result column's table, as its definition says (`schema`,
/// `org_table`, through an alias too). None for an expression's column,
/// whose `org_table` is empty.
fn table_origins(columns: &[mysql_async::Column]) -> Vec<Option<TableOrigin>> {
    columns
        .iter()
        .map(|column| {
            let table = column.org_table_str();
            (!table.is_empty()).then(|| {
                TableOrigin::Named(ObjectRef::new(
                    column.schema_str().into_owned(),
                    table.into_owned(),
                ))
            })
        })
        .collect()
}
```

Add `TableOrigin` to `mysql.rs`'s `use crate::{...}` line. In
`mysql/script.rs` and `mysql/script/one.rs`, import it the way they import
`column_metas` from `super` (`use super::{..., table_origins};` or
`super::super::table_origins`, as the file already does for
`column_metas`).

In `mysql/script.rs`'s `run_statement`, after
`let columns = column_metas(result.columns_ref());` add
`let tables = table_origins(result.columns_ref());`, and its last
`StatementOutcome::Rows` gains `tables,`.

In `mysql/script/one.rs`'s `answered`, after
`let columns = column_metas(&answer.columns);` add
`let tables = table_origins(&answer.columns);`, and its
`StatementOutcome::Rows` gains `tables,`.

- [ ] **Step 4: Run the tests on MySQL and on MariaDB**

Run: `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist cargo test --locked -p tabletist-db --test mysql`
Run: `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53307/tabletist cargo test --locked -p tabletist-db --test mysql`
Expected: PASS on both.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db/src/mysql.rs crates/tabletist-db/src/mysql crates/tabletist-db/tests/mysql.rs
git commit -m "Say which MySQL table each result column was read from"
```

---

### Task 4: SQLite fills `tables` from the column metadata

`tabletist-sqlite-ffi::result_columns` already reads each column's
database, table and origin (the bundled SQLite is built with its column
metadata); `declared_columns` drops them. Keep them for a script's rows.

**Files:**
- Modify: `crates/tabletist-db/src/sqlite.rs:489-550` (`statement`), `:642-657` (`declared_columns`)
- Test: `crates/tabletist-db/tests/sqlite.rs`

- [ ] **Step 1: Write the failing test**

Append to `crates/tabletist-db/tests/sqlite.rs` (add `ObjectRef`,
`StatementOutcome` and `TableOrigin` to its `use tabletist_db::{...}`
line if they are not there):

```rust
fn last_rows(outcome: &tabletist_db::ScriptOutcome) -> &StatementOutcome {
    &outcome.results.last().expect("a statement ran").outcome
}

#[tokio::test]
async fn a_results_columns_say_the_table_they_were_read_from() {
    let (connection, _dir) = fixture().await;
    let users = TableOrigin::Named(ObjectRef::new("main", "users"));
    let outcome = run(
        &connection,
        "SELECT id, email AS mail, id + 1 AS next FROM users ORDER BY id",
    )
    .await
    .unwrap();
    let rows = last_rows(&outcome);
    assert_eq!(rows.table_of(0), Some(&users));
    assert_eq!(rows.table_of(1), Some(&users), "through an alias");
    assert_eq!(rows.table_of(2), None, "an expression");
    // Why the text is read as well: SQLite names a view's column after
    // the table under it, and a UNION's after its leftmost SELECT.
    let outcome = run(&connection, "SELECT id FROM active_users").await.unwrap();
    assert_eq!(last_rows(&outcome).table_of(0), Some(&users), "a view");
    let outcome = run(&connection, "SELECT id FROM users UNION SELECT id FROM orders")
        .await
        .unwrap();
    assert_eq!(last_rows(&outcome).table_of(0), Some(&users), "a UNION");
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test --locked -p tabletist-db --test sqlite results_columns_say`
Expected: FAIL, `left: None`.

- [ ] **Step 3: Keep the origins**

In `crates/tabletist-db/src/sqlite.rs`, add `TableOrigin` to the
`use crate::{...}` line, and replace `declared_columns` with:

```rust
/// The statement's result columns as `tabletist-sqlite-ffi` reads them
/// (names and types as bytes, and where each was read from), for `text`
/// prepared again: they must be as many as `statement` has.
fn checked_columns(
    connection: &rusqlite::Connection,
    statement: &rusqlite::Statement<'_>,
    text: &str,
) -> Result<Vec<tabletist_sqlite_ffi::ResultColumn>> {
    let columns = tabletist_sqlite_ffi::result_columns(connection, text).map_err(map_error)?;
    // Another process can change the file's schema between the two
    // preparations.
    if columns.len() != statement.column_count() {
        return Err(Error::query(
            "The file's schema changed while this was read. Try again.",
        ));
    }
    Ok(columns)
}

fn declared_columns(
    connection: &rusqlite::Connection,
    statement: &rusqlite::Statement<'_>,
    text: &str,
) -> Result<Vec<(String, String)>> {
    Ok(checked_columns(connection, statement, text)?
        .into_iter()
        .map(|column| (column.name, column.decl_type))
        .collect())
}

/// Each result column's table, as SQLite says: through a view to the
/// table under it, and for a compound SELECT its leftmost's. None for an
/// expression's column.
fn table_origins(columns: &[tabletist_sqlite_ffi::ResultColumn]) -> Vec<Option<TableOrigin>> {
    columns
        .iter()
        .map(|column| {
            column.origin.as_ref().map(|origin| {
                TableOrigin::Named(ObjectRef::new(origin.database.clone(), origin.table.clone()))
            })
        })
        .collect()
}
```

In `statement`, replace
`let declared = declared_columns(connection, &statement, text)?;` with:

```rust
    let columns = checked_columns(connection, &statement, text)?;
    let tables = table_origins(&columns);
    let declared: Vec<(String, String)> = columns
        .into_iter()
        .map(|column| (column.name, column.decl_type))
        .collect();
```

and its final `StatementOutcome::Rows` gains `tables,`.

- [ ] **Step 4: Run the tests**

Run: `cargo test --locked -p tabletist-db --test sqlite`
Run: `cargo test --locked -p tabletist-db --lib sqlite`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db/src/sqlite.rs crates/tabletist-db/tests/sqlite.rs
git commit -m "Say which SQLite table each result column was read from"
```

---

### Task 5: `sql::one_table` reads the statement's shape

**Files:**
- Create: `crates/tabletist-db/src/sql/shape.rs`
- Modify: `crates/tabletist-db/src/sql.rs:11` (module and re-exports)
- Modify: `crates/tabletist-db/src/agent.rs:515` (`on_a_deep_stack` becomes `pub(crate)`)

- [ ] **Step 1: Write the module with its tests, and the function as a stub**

Create `crates/tabletist-db/src/sql/shape.rs`:

```rust
//! Whether a statement's result is one table's rows, read on its text:
//! what deleting a SQL editor's result's rows asks first
//! (`docs/superpowers/specs/2026-12-08-sql-result-deleting-design.md`).
//! Which table that is, the database says ([`crate::TableOrigin`]); the
//! text says only that there is one, and how the key reaches the result.

use sqlparser::ast::{
    Expr, Ident, ObjectNamePart, Query, SelectFlavor, SelectItem, SelectItemQualifiedWildcardKind,
    SetExpr, Statement, TableFactor, WildcardAdditionalOptions,
};
use sqlparser::dialect::{
    BigQueryDialect, DuckDbDialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect,
};
use sqlparser::parser::Parser;

use crate::{Dialect, ObjectRef};

/// A name as the text wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    pub value: String,
    /// In quotes, which keep its letters as they are.
    pub quoted: bool,
}

/// One item of the select list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// `*`, or `<table>.*` of the one table, with nothing after it.
    Wildcard,
    /// A plain reference to a column of the table, alone or qualified by
    /// the table, with the alias it is shown under.
    Column { column: Name, alias: Option<Name> },
    /// Anything else: an expression, a subquery, a function, a cast.
    Other,
}

/// A `SELECT` from one table, as its text says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneTable {
    pub schema: Option<Name>,
    pub name: Name,
    pub alias: Option<Name>,
    pub items: Vec<Item>,
}

/// The longest text read for its shape, in bytes: as an agent's.
const MAX_BYTES: usize = crate::agent::MAX_SQL_BYTES;

/// The one table `statement` reads, and its select list, where the text
/// is one plain `SELECT` from one named table with no join; `None` for
/// every other text, and for text sqlparser does not read.
pub fn one_table(dialect: Dialect, statement: &str) -> Option<OneTable> {
    let _ = (dialect, statement, MAX_BYTES);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(value: &str) -> Name {
        Name {
            value: value.into(),
            quoted: false,
        }
    }

    fn column(value: &str) -> Item {
        Item::Column {
            column: name(value),
            alias: None,
        }
    }

    const EVERY: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

    #[test]
    fn a_select_from_one_table_is_read() {
        for dialect in EVERY {
            let shape = one_table(dialect, "SELECT * FROM books WHERE price > 20 ORDER BY id LIMIT 5")
                .unwrap_or_else(|| panic!("{dialect:?}"));
            assert_eq!(
                shape,
                OneTable {
                    schema: None,
                    name: name("books"),
                    alias: None,
                    items: vec![Item::Wildcard],
                }
            );
            let shape = one_table(
                dialect,
                "SELECT b.id, b.title AS name, price * 2, b.* FROM shop.books AS b",
            )
            .unwrap_or_else(|| panic!("{dialect:?}"));
            assert_eq!(shape.schema, Some(name("shop")));
            assert_eq!(shape.alias, Some(name("b")));
            assert_eq!(
                shape.items,
                vec![
                    column("id"),
                    Item::Column {
                        column: name("title"),
                        alias: Some(name("name")),
                    },
                    Item::Other,
                    Item::Wildcard,
                ]
            );
        }
    }

    #[test]
    fn quoting_is_kept() {
        let shape = one_table(Dialect::Postgres, r#"SELECT "Id" FROM "Books""#).unwrap();
        assert_eq!(
            shape.name,
            Name {
                value: "Books".into(),
                quoted: true,
            }
        );
        assert_eq!(
            shape.items,
            vec![Item::Column {
                column: Name {
                    value: "Id".into(),
                    quoted: true,
                },
                alias: None,
            }]
        );
    }

    #[test]
    fn subqueries_outside_the_from_are_other_items_or_none() {
        for dialect in EVERY {
            let shape = one_table(
                dialect,
                "SELECT id, (SELECT name FROM authors WHERE authors.id = author_id) FROM books \
                 WHERE author_id IN (SELECT id FROM authors)",
            )
            .unwrap_or_else(|| panic!("{dialect:?}"));
            assert_eq!(shape.items, vec![column("id"), Item::Other]);
        }
    }

    #[test]
    fn a_qualifier_of_another_table_is_no_column_of_this_one() {
        // `a.id` with `books` aliased `b`: no plain reference to `books`.
        let shape = one_table(Dialect::Postgres, "SELECT a.id FROM books b").unwrap();
        assert_eq!(shape.items, vec![Item::Other]);
        // Aliased, the table's own name no longer qualifies its columns.
        let shape = one_table(Dialect::Postgres, "SELECT books.id FROM books b").unwrap();
        assert_eq!(shape.items, vec![Item::Other]);
    }

    #[test]
    fn every_other_shape_is_refused() {
        for dialect in EVERY {
            for text in [
                "SELECT a.id, b.title FROM books a JOIN books b ON b.id = a.sequel_id",
                "SELECT * FROM books, authors",
                "SELECT id FROM books UNION SELECT id FROM archived_books",
                "WITH cheap AS (SELECT * FROM books) SELECT * FROM cheap",
                "SELECT * FROM (SELECT * FROM books) AS b",
                "SELECT 1",
                "VALUES (1)",
                "DELETE FROM books",
                "SELECT * FROM books; SELECT * FROM books",
                "SELECT * FROM books AS b (x, y)",
                "SELECT * FROM",
                "",
            ] {
                assert_eq!(one_table(dialect, text), None, "{dialect:?}: {text}");
            }
        }
        assert_eq!(one_table(Dialect::Postgres, "SELECT * INTO copy FROM books"), None);
        assert_eq!(one_table(Dialect::Postgres, "SELECT * FROM generate_series(1, 3)"), None);
        assert_eq!(one_table(Dialect::Postgres, "SELECT * FROM a.b.books"), None);
    }

    // If the app's tokenizer (`sql::tokenize`) does not mark `/*M!` as
    // executable, it must learn to before this passes: MariaDB runs it.
    #[test]
    fn a_mysql_executable_comment_is_refused() {
        // MySQL runs what the comment holds; sqlparser reads it as a comment.
        for text in [
            "SELECT /*! author_id AS */ id FROM books",
            "SELECT /*!80000 author_id AS */ id FROM books",
            "SELECT /*M! author_id AS */ id FROM books",
        ] {
            assert_eq!(one_table(Dialect::MySql, text), None, "{text}");
        }
    }

    #[test]
    fn text_over_the_cap_is_not_read() {
        let long = format!("SELECT * FROM books WHERE {} 1 = 1", "1 = 1 AND ".repeat(MAX_BYTES / 8));
        assert_eq!(one_table(Dialect::Postgres, &long), None);
    }
}
```

In `crates/tabletist-db/src/sql.rs`, after `pub mod format;`:

```rust
mod shape;
pub use shape::{Item, Name, OneTable, one_table};
```

In `crates/tabletist-db/src/agent.rs`, line 515:
`fn on_a_deep_stack<T: Send>` becomes `pub(crate) fn on_a_deep_stack<T: Send>`.

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test --locked -p tabletist-db --lib sql::shape`
Expected: the `a_select_from_one_table_is_read`, `quoting_is_kept`,
`subqueries_outside_the_from_...` and `a_qualifier_...` tests FAIL
(`None`); the refusal tests pass already.

- [ ] **Step 3: Implement `one_table`**

Replace the stub in `shape.rs` with:

```rust
pub fn one_table(dialect: Dialect, statement: &str) -> Option<OneTable> {
    if statement.len() > MAX_BYTES {
        return None;
    }
    // MySQL runs what an executable comment holds, which sqlparser reads
    // as a comment: the text would say one thing and the server run
    // another.
    if super::tokenize(dialect, statement)
        .iter()
        .any(|token| token.kind == super::TokenKind::ExecutableComment)
    {
        return None;
    }
    // sqlparser builds a tree as deep as the text nests, and dropping it
    // takes a frame a level: on the agents' deep stack, as theirs is.
    crate::agent::on_a_deep_stack(|| parsed(dialect, statement))
        .ok()
        .flatten()
}

fn parsed(dialect: Dialect, text: &str) -> Option<OneTable> {
    let parser: &dyn sqlparser::dialect::Dialect = match dialect {
        Dialect::Postgres => &PostgreSqlDialect {},
        Dialect::MySql => &MySqlDialect {},
        Dialect::Sqlite => &SQLiteDialect {},
        Dialect::BigQuery => &BigQueryDialect {},
        Dialect::DuckDb => &DuckDbDialect {},
    };
    let statements = Parser::parse_sql(parser, text).ok()?;
    let [Statement::Query(query)] = statements.as_slice() else {
        return None;
    };
    select_of(dialect, query)
}

fn select_of(dialect: Dialect, query: &Query) -> Option<OneTable> {
    // Only what a plain SELECT has. ORDER BY, LIMIT, FETCH and FOR UPDATE
    // change which rows come, not what a row is.
    if query.with.is_some()
        || query.for_clause.is_some()
        || query.settings.is_some()
        || query.format_clause.is_some()
        || !query.pipe_operators.is_empty()
    {
        return None;
    }
    let SetExpr::Select(select) = query.body.as_ref() else {
        return None;
    };
    if select.into.is_some()
        || select.exclude.is_some()
        || select.value_table_mode.is_some()
        || !select.lateral_views.is_empty()
        || !select.connect_by.is_empty()
        || select.flavor != SelectFlavor::Standard
    {
        return None;
    }
    let [from] = select.from.as_slice() else {
        return None;
    };
    if !from.joins.is_empty() {
        return None;
    }
    // Named field by field: a field a later sqlparser adds must be decided.
    let TableFactor::Table {
        name,
        alias,
        args,
        with_hints,
        version,
        with_ordinality,
        partitions,
        json_path,
        sample,
        index_hints: _,
    } = &from.relation
    else {
        return None;
    };
    if args.is_some()
        || !with_hints.is_empty()
        || version.is_some()
        || *with_ordinality
        || !partitions.is_empty()
        || json_path.is_some()
        || sample.is_some()
    {
        return None;
    }
    // `AS b (x, y)` names the table's columns otherwise.
    if alias.as_ref().is_some_and(|alias| !alias.columns.is_empty()) {
        return None;
    }
    let parts = identifiers(&name.0)?;
    let (schema, table) = match parts.as_slice() {
        [table] => (None, *table),
        [schema, table] => (Some(*schema), *table),
        _ => return None,
    };
    let alias = alias.as_ref().map(|alias| &alias.name);
    // What qualifies a column of this table: its alias where it has one
    // (the name is out of reach then), else its name, with or without
    // its schema.
    let qualifies = |qualifier: &[Ident]| -> bool {
        let same = |written: &Ident, other: &Ident| fold(dialect, written) == fold(dialect, other);
        match (alias, qualifier) {
            (Some(alias), [only]) => same(only, alias),
            (Some(_), _) => false,
            (None, [only]) => same(only, table),
            (None, [written_schema, only]) => {
                schema.is_some_and(|schema| same(written_schema, schema)) && same(only, table)
            }
            (None, _) => false,
        }
    };
    let items = select
        .projection
        .iter()
        .map(|item| item_of(item, &qualifies))
        .collect::<Option<Vec<_>>>()?;
    Some(OneTable {
        schema: schema.map(written),
        name: written(table),
        alias: alias.map(written),
        items,
    })
}

/// One select item; `None` refuses the whole statement (a wildcard with
/// more after it: `* REPLACE (x AS id)` makes a column of an expression).
fn item_of(item: &SelectItem, qualifies: &impl Fn(&[Ident]) -> bool) -> Option<Item> {
    Some(match item {
        SelectItem::Wildcard(options) => {
            plain(options)?;
            Item::Wildcard
        }
        SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::ObjectName(name), options) => {
            plain(options)?;
            let parts: Vec<Ident> = identifiers(&name.0)?.into_iter().cloned().collect();
            if !qualifies(&parts) {
                return None;
            }
            Item::Wildcard
        }
        SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::Expr(_), _) => return None,
        SelectItem::UnnamedExpr(expr) => match column_of(expr, qualifies) {
            Some(column) => Item::Column {
                column,
                alias: None,
            },
            None => Item::Other,
        },
        SelectItem::ExprWithAlias { expr, alias } => match column_of(expr, qualifies) {
            Some(column) => Item::Column {
                column,
                alias: Some(written(alias)),
            },
            None => Item::Other,
        },
        SelectItem::ExprWithAliases { .. } => Item::Other,
    })
}

/// `Some(())` for a wildcard with nothing after it.
fn plain(options: &WildcardAdditionalOptions) -> Option<()> {
    let WildcardAdditionalOptions {
        wildcard_token: _,
        opt_ilike,
        opt_exclude,
        opt_except,
        opt_replace,
        opt_rename,
        opt_alias,
    } = options;
    (opt_ilike.is_none()
        && opt_exclude.is_none()
        && opt_except.is_none()
        && opt_replace.is_none()
        && opt_rename.is_none()
        && opt_alias.is_none())
    .then_some(())
}

/// The column `expr` reads as it is, where it is a plain reference to one
/// of this table's: `id`, `b.id`, `(id)`. Every other expression is none,
/// a cast too (PostgreSQL names `id::text` after `id`).
fn column_of(expr: &Expr, qualifies: &impl Fn(&[Ident]) -> bool) -> Option<Name> {
    match expr {
        Expr::Identifier(ident) => Some(written(ident)),
        Expr::CompoundIdentifier(parts) => match parts.split_last() {
            Some((column, qualifier)) if !qualifier.is_empty() && qualifies(qualifier) => {
                Some(written(column))
            }
            _ => None,
        },
        Expr::Nested(inner) => column_of(inner, qualifies),
        _ => None,
    }
}

/// The parts of a name, where each is a plain identifier.
fn identifiers(parts: &[ObjectNamePart]) -> Option<Vec<&Ident>> {
    parts
        .iter()
        .map(|part| match part {
            ObjectNamePart::Identifier(ident) => Some(ident),
            ObjectNamePart::Function(_) => None,
        })
        .collect()
}

fn written(ident: &Ident) -> Name {
    Name {
        value: ident.value.clone(),
        quoted: ident.quote_style.is_some(),
    }
}

/// A written name as the database compares it: PostgreSQL folds an
/// unquoted one to lower case; MySQL and SQLite compare a column's name,
/// and here a table's, without ASCII case.
fn fold(dialect: Dialect, ident: &Ident) -> String {
    folded(dialect, &written(ident))
}

fn folded(dialect: Dialect, name: &Name) -> String {
    match dialect {
        Dialect::Postgres if name.quoted => name.value.clone(),
        Dialect::Postgres => name.value.to_lowercase(),
        Dialect::MySql | Dialect::Sqlite => name.value.to_ascii_lowercase(),
        Dialect::BigQuery | Dialect::DuckDb => name.value.clone(),
    }
}

/// A name as the catalog stores it, made comparable with [`folded`].
fn stored(dialect: Dialect, name: &str) -> String {
    match dialect {
        Dialect::Postgres | Dialect::BigQuery | Dialect::DuckDb => name.to_owned(),
        Dialect::MySql | Dialect::Sqlite => name.to_ascii_lowercase(),
    }
}
```

`stored` and the `ObjectRef` import are first used in Task 6, so the
compiler warns about them until then. Tasks 5 and 6 are committed
together, after Task 6.

If `SelectFlavor` does not implement `PartialEq` in this sqlparser, use
`!matches!(select.flavor, SelectFlavor::Standard)`. If `TableFactor::Table`
has a field not listed above, the compiler names it: decide it as the
others are (refuse anything that changes which rows or columns come).

- [ ] **Step 4: Run the tests**

Run: `cargo test --locked -p tabletist-db --lib sql::shape`
Expected: PASS.

- [ ] **Step 5: Commit (with Task 6, see Step 3)**

---

### Task 6: `key_shown` and `names_table`

**Files:**
- Modify: `crates/tabletist-db/src/sql/shape.rs`
- Modify: `crates/tabletist-db/src/sql.rs` (re-export)

- [ ] **Step 1: Write the failing tests**

Add to `mod tests` in `shape.rs`:

```rust
    fn shown(dialect: Dialect, text: &str, key: &[&str], result: &[&str]) -> bool {
        let shape = one_table(dialect, text).unwrap_or_else(|| panic!("{text}"));
        let key: Vec<String> = key.iter().map(|&name| name.into()).collect();
        let result: Vec<String> = result.iter().map(|&name| name.into()).collect();
        key_shown(dialect, &shape, &key, &result)
    }

    #[test]
    fn the_key_is_shown_as_stored_from_a_wildcard_or_a_plain_reference() {
        let pg = Dialect::Postgres;
        assert!(shown(pg, "SELECT * FROM books", &["id"], &["id", "title"]));
        assert!(shown(pg, "SELECT b.* FROM books b", &["id"], &["id", "title"]));
        assert!(shown(pg, "SELECT title, id FROM books", &["id"], &["title", "id"]));
        assert!(shown(pg, "SELECT b.id AS id FROM books b", &["id"], &["id"]));
        assert!(shown(pg, "SELECT ID FROM books", &["id"], &["id"]), "PostgreSQL folds it");
        assert!(shown(
            pg,
            "SELECT book_id, author_id, role FROM book_authors",
            &["book_id", "author_id"],
            &["book_id", "author_id", "role"]
        ));
    }

    #[test]
    fn a_key_made_of_something_else_is_not_shown() {
        let pg = Dialect::Postgres;
        // Another column under the key's name.
        assert!(!shown(pg, "SELECT author_id AS id, title FROM books", &["id"], &["id", "title"]));
        // An expression PostgreSQL names after the column.
        assert!(!shown(pg, "SELECT id::text FROM books", &["id"], &["id"]));
        assert!(!shown(pg, "SELECT (SELECT id FROM authors LIMIT 1) FROM books", &["id"], &["id"]));
        // The key and something else under its name: twice in the result.
        assert!(!shown(pg, "SELECT *, 1 AS id FROM books", &["id"], &["id", "title", "id"]));
        assert!(!shown(
            pg,
            "SELECT id, (SELECT id FROM authors LIMIT 1) FROM books",
            &["id"],
            &["id", "id"]
        ));
        // The key under another name, or left out.
        assert!(!shown(pg, "SELECT id AS book_id FROM books", &["id"], &["book_id"]));
        assert!(!shown(pg, "SELECT title FROM books", &["id"], &["title"]));
        // A composite key with one part missing.
        assert!(!shown(
            pg,
            "SELECT book_id, role FROM book_authors",
            &["book_id", "author_id"],
            &["book_id", "role"]
        ));
        // A quoted name keeps its case on PostgreSQL.
        assert!(!shown(pg, r#"SELECT "ID" FROM books"#, &["id"], &["ID"]));
    }

    #[test]
    fn a_mysql_result_names_a_column_as_written() {
        // MySQL names the result's column as the select list spells it,
        // which is not the stored name: refused, which is safe.
        assert!(!shown(Dialect::MySql, "SELECT ID FROM books", &["id"], &["ID"]));
        assert!(shown(Dialect::MySql, "SELECT id FROM books", &["id"], &["id"]));
        assert!(shown(Dialect::Sqlite, "SELECT * FROM books", &["id"], &["id"]));
    }

    #[test]
    fn the_table_the_text_names_is_compared_as_the_database_compares() {
        let books = ObjectRef::new("public", "books");
        let pg = |text| one_table(Dialect::Postgres, text).unwrap();
        assert!(names_table(Dialect::Postgres, &pg("SELECT * FROM books"), &books));
        assert!(names_table(Dialect::Postgres, &pg("SELECT * FROM Public.BOOKS"), &books));
        assert!(!names_table(Dialect::Postgres, &pg(r#"SELECT * FROM "Books""#), &books));
        assert!(!names_table(Dialect::Postgres, &pg("SELECT * FROM shop.books"), &books));
        assert!(!names_table(Dialect::Postgres, &pg("SELECT * FROM cheap_books"), &books));
        let main_books = ObjectRef::new("main", "books");
        let lite = one_table(Dialect::Sqlite, "SELECT * FROM Books").unwrap();
        assert!(names_table(Dialect::Sqlite, &lite, &main_books));
    }
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --locked -p tabletist-db --lib sql::shape`
Expected: compile error, `key_shown` and `names_table` not found.

- [ ] **Step 3: Implement**

Add to `shape.rs`, after `one_table`:

```rust
/// Whether the result shows each of `key`'s columns as the table stores
/// it: its name is the name of exactly one of `result`'s columns (as the
/// driver returned them), and the select list has `*` or exactly one plain
/// reference to it shown under its own name. Together these leave no way
/// for that column to be anything else: an expression named like the key
/// is an [`Item::Other`], so either the key's own reference is there too
/// and the name is in the result twice, or nothing makes the key.
pub fn key_shown(dialect: Dialect, shape: &OneTable, key: &[String], result: &[String]) -> bool {
    !key.is_empty()
        && key.iter().all(|key| {
            let once = result.iter().filter(|name| *name == key).count() == 1;
            let made = shape.items.contains(&Item::Wildcard)
                || shape
                    .items
                    .iter()
                    .filter(|item| makes(dialect, item, key))
                    .count()
                    == 1;
            once && made
        })
}

/// Whether `item` is a plain reference to `key`, shown under its own name.
fn makes(dialect: Dialect, item: &Item, key: &str) -> bool {
    let Item::Column { column, alias } = item else {
        return false;
    };
    let is_key = |name: &Name| folded(dialect, name) == stored(dialect, key);
    is_key(column) && alias.as_ref().is_none_or(is_key)
}

/// Whether the text's table is `table`: the same name, and the same
/// schema where the text gives one, compared as the database compares.
pub fn names_table(dialect: Dialect, shape: &OneTable, table: &ObjectRef) -> bool {
    folded(dialect, &shape.name) == stored(dialect, &table.name)
        && shape
            .schema
            .as_ref()
            .is_none_or(|schema| folded(dialect, schema) == stored(dialect, &table.schema))
}
```

In `sql.rs`, the re-export becomes:

```rust
pub use shape::{Item, Name, OneTable, key_shown, names_table, one_table};
```

- [ ] **Step 4: Run the tests and clippy**

Run: `cargo test --locked -p tabletist-db --lib sql::shape`
Run: `cargo clippy --locked -p tabletist-db --all-targets -- -D warnings`
Expected: PASS, no warnings.

- [ ] **Step 5: Commit Tasks 5 and 6**

```bash
git add crates/tabletist-db/src/sql.rs crates/tabletist-db/src/sql/shape.rs crates/tabletist-db/src/agent.rs
git commit -m "Read whether a statement is one SELECT from one table, and how its key is shown"
```

---

### Task 7: `Connection::result_table`

**Files:**
- Modify: `crates/tabletist-db/src/lib.rs` (beside `describe`, line ~506)
- Modify: `crates/tabletist-db/src/pg.rs`, `mysql.rs`, `sqlite.rs` (inherent methods on each `Conn`)
- Test: `crates/tabletist-db/tests/postgres.rs`, `mysql.rs`, `sqlite.rs`

- [ ] **Step 1: Write the failing tests**

`crates/tabletist-db/tests/sqlite.rs` (add `ResultTable` to its `use`):

```rust
#[tokio::test]
async fn a_results_table_is_named_with_its_kind() {
    let (connection, _dir) = fixture().await;
    let named = |schema: &str, name: &str| TableOrigin::Named(ObjectRef::new(schema, name));
    assert_eq!(
        connection.result_table(&named("main", "users")).await.unwrap(),
        ResultTable {
            object: ObjectRef::new("main", "users"),
            kind: ObjectKind::Table,
            apart: false,
        }
    );
    assert_eq!(
        connection.result_table(&named("main", "active_users")).await.unwrap().kind,
        ObjectKind::View
    );
    assert!(connection.result_table(&named("temp", "scratch")).await.unwrap().apart);
    assert!(connection.result_table(&named("main", "gone")).await.is_err());
    assert!(connection.result_table(&TableOrigin::Oid(1)).await.is_err());
}
```

`crates/tabletist-db/tests/postgres.rs` (add `ResultTable`, `ObjectRef`):

```rust
/// The table the first column of `text`'s last statement was read from.
async fn first_origin(connection: &Connection, text: &str) -> TableOrigin {
    let outcome = run(connection, text, 10).await.unwrap();
    last_rows(&outcome)
        .table_of(0)
        .cloned()
        .expect("a column of a relation")
}

#[tokio::test]
async fn a_results_table_is_named_by_its_oid() {
    let Some(connection) = connect().await else {
        return;
    };
    let origin = |text| first_origin(&connection, text);
    let users = origin("SELECT id FROM users").await;
    assert_eq!(
        connection.result_table(&users).await.unwrap(),
        ResultTable {
            object: ObjectRef::new("public", "users"),
            kind: ObjectKind::Table,
            apart: false,
        }
    );
    let invoices = origin("SET search_path = billing; SELECT * FROM invoices").await;
    assert_eq!(
        connection.result_table(&invoices).await.unwrap().object,
        ObjectRef::new("billing", "invoices"),
        "the table the run read, not the one the name finds now"
    );
    let view = origin("SELECT id FROM active_users").await;
    assert_eq!(connection.result_table(&view).await.unwrap().kind, ObjectKind::View);
    let counts = origin("SELECT n FROM user_counts").await;
    assert_eq!(
        connection.result_table(&counts).await.unwrap().kind,
        ObjectKind::MaterializedView
    );
    assert!(connection.result_table(&TableOrigin::Oid(0)).await.is_err());
    let named = TableOrigin::Named(ObjectRef::new("public", "users"));
    assert!(connection.result_table(&named).await.is_err());
}
```

`crates/tabletist-db/tests/mysql.rs` (add `ResultTable`):

```rust
#[tokio::test]
async fn a_results_table_is_named_with_its_kind() {
    let Some(connection) = connect().await else {
        return;
    };
    let outcome = run(&connection, "SELECT id FROM users", 10).await.unwrap();
    let users = last_rows(&outcome).table_of(0).cloned().unwrap();
    let table = connection.result_table(&users).await.unwrap();
    assert_eq!(table.object.name, "users");
    assert_eq!((table.kind, table.apart), (ObjectKind::Table, false));
    let TableOrigin::Named(users_ref) = &users else {
        panic!("MySQL names its tables");
    };
    let view = TableOrigin::Named(ObjectRef::new(users_ref.schema.clone(), "active_users"));
    assert_eq!(connection.result_table(&view).await.unwrap().kind, ObjectKind::View);
    // A TEMPORARY table is in no catalog.
    let temporary = TableOrigin::Named(ObjectRef::new(users_ref.schema.clone(), "no_such_table"));
    assert!(connection.result_table(&temporary).await.unwrap().apart);
    assert!(connection.result_table(&TableOrigin::Oid(1)).await.is_err());
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --locked -p tabletist-db --test sqlite results_table_is_named`
Expected: compile error, no method `result_table`.

- [ ] **Step 3: Implement**

With the method in place, link it from the docs Task 1 left as plain
text (a link to it before it existed failed `cargo doc`): in
`crates/tabletist-db/src/script.rs`, `TableOrigin::Oid`'s doc becomes
"PostgreSQL: the relation's OID (`RowDescription`), which
[`crate::Connection::result_table`] names." and `ResultTable`'s
"The table a [`TableOrigin`] names, as
[`crate::Connection::result_table`] finds it."

`crates/tabletist-db/src/lib.rs`, after `describe`:

```rust
    /// The table `origin` names, with its kind, and whether a save would
    /// write it ([`ResultTable::apart`]): what deleting a SQL editor's
    /// result's rows needs before it describes the table. An error for an
    /// origin of another engine's kind, for a table that is gone, and for
    /// a PostgreSQL relation that is no table or view (a foreign table).
    pub async fn result_table(&self, origin: &TableOrigin) -> Result<ResultTable> {
        match (&self.inner, origin) {
            (Inner::Postgres(conn), TableOrigin::Oid(oid)) => conn.result_table(*oid).await,
            (Inner::MySql(conn), TableOrigin::Named(object)) => conn.result_table(object).await,
            (Inner::Sqlite(conn), TableOrigin::Named(object)) => conn.result_table(object).await,
            (
                Inner::Postgres(_)
                | Inner::MySql(_)
                | Inner::Sqlite(_)
                | Inner::BigQuery(_)
                | Inner::Redis(_)
                | Inner::Files(_),
                _,
            ) => Err(Error::query("This connection does not name a result's table")),
        }
    }
```

`crates/tabletist-db/src/pg.rs` (an inherent `impl Conn` block, beside
`catalog`; add `ResultTable` to the `use crate::{...}` line):

```rust
/// A relation by its OID: its schema, name, kind and persistence.
const RESULT_TABLE_SQL: &str = "\
SELECT n.nspname, c.relname, c.relkind::text, c.relpersistence::text
FROM pg_class c
JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE c.oid = $1";

    /// See [`crate::Connection::result_table`].
    pub(crate) async fn result_table(&self, oid: u32) -> Result<ResultTable> {
        let rows = self.catalog(RESULT_TABLE_SQL, &[(&oid, Type::OID)]).await?;
        let Some(row) = rows.first() else {
            return Err(Error::query("The table this result was read from no longer exists"));
        };
        let schema: String = column(row, 0)?;
        let name: String = column(row, 1)?;
        let kind: String = column(row, 2)?;
        let persistence: String = column(row, 3)?;
        let kind = match kind.as_str() {
            "r" | "p" => ObjectKind::Table,
            "v" => ObjectKind::View,
            "m" => ObjectKind::MaterializedView,
            _ => return Err(Error::query("This result was not read from a table or a view")),
        };
        Ok(ResultTable {
            object: ObjectRef::new(schema, name),
            kind,
            apart: persistence == "t",
        })
    }
```

(`RESULT_TABLE_SQL` goes at module level, the method in `impl Conn`.)

`crates/tabletist-db/src/mysql.rs` (inherent `impl Conn`, beside
`catalog`; add `ResultTable`):

```rust
/// A table's type by its database and name.
const TABLE_TYPE: &str =
    "SELECT TABLE_TYPE FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?";

    /// See [`crate::Connection::result_table`]. A `TEMPORARY` table is in
    /// no catalog: a name the catalog does not list is taken for one.
    pub(crate) async fn result_table(&self, object: &ObjectRef) -> Result<ResultTable> {
        let types: Vec<(String,)> = self
            .catalog(TABLE_TYPE, (&object.schema, &object.name))
            .await?;
        let (kind, apart) = match types.first().map(|(kind,)| kind.as_str()) {
            // MariaDB's system-versioned tables are tables.
            Some("BASE TABLE" | "SYSTEM VERSIONED") => (ObjectKind::Table, false),
            Some("VIEW" | "SYSTEM VIEW") => (ObjectKind::View, false),
            Some(_) => return Err(Error::query("This result was not read from a table or a view")),
            None => (ObjectKind::Table, true),
        };
        Ok(ResultTable {
            object: object.clone(),
            kind,
            apart,
        })
    }
```

`crates/tabletist-db/src/sqlite.rs` (inherent `impl Conn`, beside `run`;
add `ResultTable` and `use rusqlite::OptionalExtension;` if not there):

```rust
    /// See [`crate::Connection::result_table`]. Only `main` is written: a
    /// table of `temp` or of an attached database is apart.
    pub(crate) async fn result_table(&self, object: &ObjectRef) -> Result<ResultTable> {
        let object = object.clone();
        self.run(move |connection| {
            if object.schema != "main" {
                return Ok(ResultTable {
                    object,
                    kind: ObjectKind::Table,
                    apart: true,
                });
            }
            let kind: Option<String> = connection
                .query_row(
                    "SELECT type FROM main.sqlite_schema \
                     WHERE name = ?1 AND type IN ('table', 'view')",
                    [&object.name],
                    |row| row.get(0),
                )
                .optional()
                .map_err(map_error)?;
            let kind = match kind.as_deref() {
                Some("table") => ObjectKind::Table,
                Some(_) => ObjectKind::View,
                None => {
                    return Err(Error::query(
                        "The table this result was read from no longer exists",
                    ));
                }
            };
            Ok(ResultTable {
                object,
                kind,
                apart: false,
            })
        })
        .await
    }
```

- [ ] **Step 4: Run the tests on every server**

Run: `cargo test --locked -p tabletist-db --test sqlite`
Run: `TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@localhost:55432/tabletist cargo test --locked -p tabletist-db --test postgres`
Run: `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist cargo test --locked -p tabletist-db --test mysql`
Run: `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53307/tabletist cargo test --locked -p tabletist-db --test mysql`
Expected: PASS.

Run: `cargo test --locked --test engines`
Expected: PASS (no `==`, `!=` or `matches!` on `Driver` or `Dialect`).

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db
git commit -m "Name the table a result was read from, with its kind"
```

---

### Task 8: the backend's `DescribeResultTable`

**Files:**
- Modify: `crates/tabletist-core/src/backend.rs` (the `Command` enum ~line 137, the `Event` enum ~line 456, `session_of` ~2882, the requests list ~2966, the closed-session answers ~3043, `running.read` ~3326, the runner ~3396, tests ~4199)
- Modify: `src/app.rs`, only if the compiler names a match on `Event`

- [ ] **Step 1: Write the failing test**

In `backend.rs`'s `mod tests`, after `connected_sqlite`:

```rust
    #[test]
    fn a_results_table_is_named_and_described_where_a_save_writes_it() {
        let (_dir, mut backend, session) = connected_sqlite();
        let mut ask = |request: u64, schema: &str, name: &str| {
            backend.send(Command::DescribeResultTable {
                session,
                request: RequestId(request),
                table: TableOrigin::Named(ObjectRef::new(schema, name)),
            });
            match backend.wait(WAIT) {
                Some(Event::ResultTable {
                    request: answered,
                    result,
                    ..
                }) if answered == RequestId(request) => result,
                other => panic!("{other:?}"),
            }
        };
        let (users, structure) = ask(2, "main", "users").unwrap();
        assert_eq!(users.kind, ObjectKind::Table);
        assert_eq!(
            structure.and_then(|structure| structure.row_key()),
            Some(vec!["id".to_owned()])
        );
        // A view and a table apart are named, and not described.
        let (view, structure) = ask(3, "main", "active_users").unwrap();
        assert_eq!((view.kind, structure), (ObjectKind::View, None));
        let (temporary, structure) = ask(4, "temp", "scratch").unwrap();
        assert!(temporary.apart && structure.is_none());
        assert!(ask(5, "main", "gone").is_err());
    }
```

Add `ResultTable` and `TableOrigin` to the test module's `use` of
`tabletist_db` (or to `backend.rs`'s own, since the enums name them).

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test --locked -p tabletist-core --lib backend::tests::a_results_table`
Expected: compile error, no variant `DescribeResultTable`.

- [ ] **Step 3: Add the command, the event and the runner**

`Command`, after `Describe`:

```rust
    /// Name the table a SQL editor's result was read from, and describe
    /// it where a save would write it (see `Connection::result_table`):
    /// what deleting the result's rows needs. A read, queued and
    /// cancelled as a `Describe` is.
    DescribeResultTable {
        session: SessionId,
        request: RequestId,
        table: TableOrigin,
    },
```

`Event`, after `Structure`:

```rust
    /// The answer to a `DescribeResultTable`: the table, and its
    /// structure where it is a table a save writes (no view, nothing
    /// apart).
    ResultTable {
        session: SessionId,
        request: RequestId,
        result: Result<(ResultTable, Option<Structure>), Error>,
    },
```

`session_of`: add `| Command::DescribeResultTable { session, .. }` after
`Command::Describe { session, .. }`. The requests list (~2966): add
`| Command::DescribeResultTable { request, .. }` after
`Command::Describe { request, .. }`. `running.read` (~3326): add
`| Command::DescribeResultTable { .. }` after `Command::Describe { .. }`.

The answer for a session that is closed or failed (~3043), after the
`Describe` arm:

```rust
        Command::DescribeResultTable {
            session, request, ..
        } => Event::ResultTable {
            session,
            request,
            result: Err(error),
        },
```

The runner (~3396), after the `Describe` arm:

```rust
            Command::DescribeResultTable {
                session,
                request,
                table,
            } => {
                let result = describe_result_table(&connection, table).await;
                let lost = lost_error(&result);
                outbox.emit(Event::ResultTable {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
```

and at module level, beside the runner's other helpers:

```rust
/// The table `origin` names, described where a save would write it.
async fn describe_result_table(
    connection: &Connection,
    origin: &TableOrigin,
) -> Result<(ResultTable, Option<Structure>), Error> {
    let table = connection.result_table(origin).await?;
    let written = match table.kind {
        ObjectKind::Table => !table.apart,
        ObjectKind::View | ObjectKind::MaterializedView => false,
    };
    if !written {
        return Ok((table, None));
    }
    let structure = connection.describe(&table.object).await?;
    Ok((table, Some(structure)))
}
```

Run: `cargo check --locked --workspace --all-targets`. Every other match
the compiler names on `Command` or `Event` gets the new variant beside
`Describe` or `Structure`, answering as they do. In `src/app.rs`, if the
reducer's match on `Event` is named, add:

```rust
            // Asked for by a SQL editor's result from slice 2 of deleting
            // its rows; nothing sends it yet.
            Event::ResultTable { .. } => {}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test --locked -p tabletist-core --lib backend::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/backend.rs src/app.rs
git commit -m "Describe the table a SQL result was read from, in the backend"
```

---

### Task 9: the spec says what was built, and every check passes

**Files:**
- Modify: `docs/superpowers/specs/2026-12-08-sql-result-deleting-design.md`

- [ ] **Step 1: Bring the spec in line**

In "Where the table comes from":

- `StatementOutcome::Rows::tables` is "empty, or as long as `columns`",
  read through `StatementOutcome::table_of`.
- SQLite: replace the rusqlite feature paragraph with "From
  `tabletist-sqlite-ffi::result_columns`, which `sqlite.rs` already calls
  for every statement and which reads `sqlite3_column_database_name` and
  `sqlite3_column_table_name` (the bundled SQLite is built with its column
  metadata). No dependency or feature changes."
- The event is `Event::ResultTable { result: Result<(ResultTable,
  Option<Structure>), Error> }`, with `ResultTable { object, kind, apart }`;
  the structure is read only for a table that is not apart.

In "The statement's shape":

- the API is `sql::one_table`, `sql::key_shown`, `sql::names_table`, with
  `Item`, `Name` and `OneTable`;
- add to the refusals: a MySQL executable comment anywhere in the text
  (`/*! ... */`, `/*M! ... */`), which MySQL runs and sqlparser skips; a
  table alias that renames columns (`AS b (x, y)`); a wildcard with
  `EXCEPT`, `REPLACE` and the like; text over 100,000 bytes;
- the text is parsed on the agents' deep stack.

Mark Slice 1 "built" with this plan's path.

- [ ] **Step 2: Run every check**

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
```

Then the database suites with the servers, as in "Before you start", on
PostgreSQL, MySQL and MariaDB. Expected: all pass, with no "skipped" in
the PostgreSQL and MySQL output.

- [ ] **Step 3: Commit**

```bash
git add docs/superpowers/specs/2026-12-08-sql-result-deleting-design.md
git commit -m "Say in the spec how slice 1 of deleting a result's rows was built"
```

---

## Not in this slice

Everything visible: `ResultTarget` on `SqlTab`, `edit::Table` over a
result, the new `Lock`s, the reducers, the grid, the keys, the messages
and the website. That is slice 2, its own plan, written once this one is
merged.

## Changed during execution

Adversarial reviews built, on the real servers, results that passed the
plan's checks and still showed keys naming other rows. The spec records
each case and the decision it led to; these tasks were added or grew:

- **Task 4b (added):** each driver reports the column a result column was
  read from, not only the table (`Origin { table, column }`, the field
  renamed `origins`). PostgreSQL by `attnum`, MySQL by `org_name` (none
  without a schema), SQLite by its origin name.
- **Tasks 5 and 6 (grew):** `one_table` also refuses grouping, `DISTINCT`,
  aggregates (a token scan, subqueries included), `FROM ONLY`, a renaming
  table alias and executable comments; `names_table` became `reads_table`;
  `makes_temporary_table` was added.
- **Task 7 (grew):** `ResultTable` carries the relation's `columns`
  (PostgreSQL), the `session_schema` (MySQL) and the `origin` it was asked
  for; SQLite decides a temp shadow inside the run (`unshadowed`, not for
  an agent's run) and again when asked.
- **Task 7c (added):** `the_table`, `key_read`, and the two entry points
  `shown_table` and `shown_key` with `NotDeletable`, including `NotLast`
  and, on MySQL and MariaDB, `WriteRun`; end-to-end tests on every engine.
- **Task 7d (added, decided 2026-12-09):** the value check:
  `RowDelete::expected`, compared with the locked row; `WriteOutcome::Changed`.
- **Task 9:** the spec was rewritten to what was built and what slice 2
  must do.
