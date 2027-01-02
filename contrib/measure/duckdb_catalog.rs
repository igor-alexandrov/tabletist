//! Phase 4.8.2.2: one way to read a snapshot's catalog, in one fresh engine
//! set up as the snapshot's is. Prints each step's time, and whether what it
//! read is what the present way reads (looked at after the clock stopped).
//!
//!     phase_catalog FILE WAY [check]
//!
//! Estimates for a diagnosis only. Every cell is written as its `Debug` text,
//! inside the clock, which the product does not do; and "no views" leaves the
//! views out of its relations, which the product may not.
//!
//! `duckdb_catalog.py` runs it. It is an example of an exported copy's
//! `tabletist-db`, and in no release.

use std::time::Instant;

type Rows = Vec<Vec<String>>;

const TABLES_AND_VIEWS: &str = "SELECT schema_name, table_name, estimated_size, false
    FROM duckdb_tables() WHERE database_name = 'snapshot' AND NOT internal
    UNION ALL SELECT schema_name, view_name, NULL, true
    FROM duckdb_views() WHERE database_name = 'snapshot' AND NOT internal ORDER BY 1, 2";
const TABLES: &str = "SELECT schema_name, table_name, estimated_size, false
    FROM duckdb_tables() WHERE database_name = 'snapshot' AND NOT internal ORDER BY 1, 2";
/// The same, with whether a table's SQL could have a generated column.
const TABLES_AND_VIEWS_MARKED: &str = "SELECT schema_name, table_name, estimated_size, false,
    contains(sql, 'GENERATED ALWAYS')
    FROM duckdb_tables() WHERE database_name = 'snapshot' AND NOT internal
    UNION ALL SELECT schema_name, view_name, NULL, true, false
    FROM duckdb_views() WHERE database_name = 'snapshot' AND NOT internal ORDER BY 1, 2";
const COLUMNS: &str = "SELECT schema_name, table_name, column_name, data_type, is_nullable,
    coalesce(is_generated, true) FROM duckdb_columns()
    WHERE database_name = 'snapshot' AND NOT internal
    ORDER BY schema_name, table_name, column_index";
const CONSTRAINTS: &str = "SELECT schema_name, table_name, unnest(constraint_column_names)
    FROM duckdb_constraints()
    WHERE database_name = 'snapshot' AND constraint_type = 'PRIMARY KEY'";

fn read(db: &duckdb::Connection, sql: &str) -> Result<Rows, duckdb::Error> {
    let mut statement = db.prepare(sql)?;
    let mut rows = statement.query([])?;
    let mut all = Vec::new();
    while let Some(row) = rows.next()? {
        let width = row.as_ref().column_count();
        all.push(
            (0..width)
                .map(|at| row.get::<_, duckdb::types::Value>(at).map(|cell| format!("{cell:?}")))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    Ok(all)
}

fn text(cell: &str) -> String {
    // `Text("…")` as Debug writes it; a name here is read back by JSON.
    serde_json::from_str(cell.trim_start_matches("Text(").trim_end_matches(')')).unwrap()
}

/// `text` as a SQL literal.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The columns of each relation through `pragma_table_info`, which binds no
/// built-in view: one statement for all of them, or one for each.
fn by_relation(db: &duckdb::Connection, relations: &Rows, together: bool) -> Rows {
    let asks: Vec<String> = relations
        .iter()
        .map(|row| {
            let (schema, name) = (text(&row[0]), text(&row[1]));
            let full = format!("snapshot.{}.{}", quoted(&schema), quoted(&name));
            format!(
                "SELECT {} AS s, {} AS t, name, type, NOT \"notnull\", cid FROM pragma_table_info({})",
                literal(&schema), literal(&name), literal(&full)
            )
        })
        .collect();
    let found = match together {
        true => read(db, &format!("{} ORDER BY 1, 2, 6", asks.join(" UNION ALL "))).unwrap(),
        false => asks.iter().flat_map(|ask| read(db, ask).unwrap()).collect(),
    };
    found.into_iter().map(|mut row| { row.truncate(5); row }).collect()
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (file, way, check) = (&words[0], words[1].as_str(), words.len() > 2);
    let config = duckdb::Config::default()
        .enable_autoload_extension(false).unwrap()
        .with("autoinstall_known_extensions", "false").unwrap()
        .with("allow_community_extensions", "false").unwrap()
        .with("allow_persistent_secrets", "false").unwrap()
        .max_memory("512MiB").unwrap()
        .threads(2).unwrap();
    let db = duckdb::Connection::open_in_memory_with_flags(config).unwrap();
    db.execute_batch(&format!(
        "SET http_proxy = ''; SET temp_directory = ''; SET max_temp_directory_size = '0B';
         SET max_execution_time = 32000; ATTACH {} AS snapshot (TYPE duckdb, READ_ONLY);
         SET enable_external_access = false; SET lock_configuration = true;",
        literal(file)
    ))
    .unwrap();
    let mut steps = Vec::new();
    let mut time = |name: &str, work: &mut dyn FnMut() -> Rows| {
        let began = Instant::now();
        let rows = work();
        steps.push(serde_json::json!([name, began.elapsed().as_secs_f64() * 1e3]));
        rows
    };
    let sql = |sql: &'static str| read(&db, sql).unwrap();
    let (relations, columns);
    match way {
        "present" => {
            relations = time("relations", &mut || sql(TABLES_AND_VIEWS));
            columns = time("columns", &mut || sql(COLUMNS));
        }
        "no views" => {
            relations = time("relations", &mut || sql(TABLES));
            columns = time("columns", &mut || sql(COLUMNS));
        }
        "columns first" => {
            columns = time("columns", &mut || sql(COLUMNS));
            relations = time("relations", &mut || sql(TABLES_AND_VIEWS));
        }
        "by relation, together" | "by relation, each" => {
            relations = time("relations", &mut || sql(TABLES_AND_VIEWS_MARKED));
            columns = time("columns", &mut || by_relation(&db, &relations, way.ends_with("together")));
        }
        _ => panic!("no such way"),
    }
    let keys = time("constraints", &mut || sql(CONSTRAINTS));
    let mut said = serde_json::json!({ "steps": steps, "relations": relations.len(), "columns": columns.len(), "keys": keys.len() });
    if check {
        let cut = |rows: &Rows, to: usize| -> Rows { rows.iter().map(|row| row[..to].to_vec()).collect() };
        let (now, all) = (sql(COLUMNS), sql(TABLES_AND_VIEWS));
        let lacking: Vec<_> = cut(&now, 5).into_iter().filter(|row| !cut(&columns, 5).contains(row)).collect();
        let more: Vec<_> = cut(&columns, 5).into_iter().filter(|row| !cut(&now, 5).contains(row)).collect();
        said["same_columns"] = (cut(&now, 5) == cut(&columns, 5)).into();
        said["columns_lacking"] = serde_json::json!(lacking);
        said["columns_more"] = serde_json::json!(more);
        // What `duckdb_columns` tells of views, where they are not listed.
        let mut named: Vec<_> = cut(&now, 2);
        named.dedup();
        said["every_relation_has_a_column_row"] = (named == cut(&all, 2)).into();
        let generated: std::collections::BTreeSet<_> = now.iter().filter(|row| row[5] == "Boolean(true)").map(|row| row[..2].to_vec()).collect();
        said["tables_excluded_now"] = serde_json::json!(generated);
        if way.starts_with("by relation") {
            let marked: std::collections::BTreeSet<_> = relations.iter().filter(|row| row[4] == "Boolean(true)").map(|row| row[..2].to_vec()).collect();
            said["marked"] = serde_json::json!(marked);
        }
    }
    println!("{said}");
}
