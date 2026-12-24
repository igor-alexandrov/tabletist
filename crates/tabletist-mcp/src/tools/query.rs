//! `run_query`: one statement that reads.

use serde_json::{Map, Value as Json, json};

use super::{Arguments, Done, Invalid, Note, Tool, schema};
use tabletist_access::Asked;
use tabletist_access::Gateway;
use tabletist_access::Refused;
use tabletist_access::Stop;
use tabletist_access::operations::{self as access, kept, kept_values};

pub const NAME: &str = "run_query";

pub fn tool() -> Tool {
    Tool {
        name: NAME,
        title: "Run a query",
        description: "Runs one SELECT (or WITH … SELECT, VALUES, or an EXPLAIN of one) on a \
                      connection. On PostgreSQL, MySQL, MariaDB, SQLite and Files connections \
                      it runs in a read-only transaction that is rolled back; on BigQuery as a \
                      query job, which has no transaction and is billed as any query is, and \
                      which has no EXPLAIN. list_connections says which (`execution`). Only a \
                      read passes the check, so nothing it runs can change data. Write values as parameters, in the form \
                      list_connections gives for the connection, and send them in `params`. \
                      The answer has `columns` and `rows`, at most the connection's rows and \
                      within its timeout; `truncated` says that rows were left out, and \
                      `truncated_by` whether by the row limit or by the answer's size. A text \
                      longer than 2,000 characters comes as {\"cut\": its start, \
                      \"characters\": its length}, and a binary value as {\"binary_bytes\": \
                      its size}. A column marked `masked` answers ••• in every row: it may be \
                      selected as it is, and not filtered, joined, sorted or computed on.",
        input: schema(
            json!({
                "connection": {
                    "type": "string",
                    "description": "The connection's name, from list_connections.",
                },
                "sql": {
                    "type": "string",
                    "description": "One statement that reads.",
                },
                "params": {
                    "type": "array",
                    "description": "The values for the statement's parameters, in order.",
                    "items": { "type": ["string", "number", "boolean", "null"] },
                },
            }),
            &["connection", "sql"],
        ),
    }
}

pub async fn call<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    arguments: &Map<String, Json>,
) -> Result<Done, Invalid> {
    let arguments = Arguments::new(NAME, arguments, &["connection", "sql", "params"])?;
    let connection = arguments.text("connection")?;
    let sql = arguments.text("sql")?;
    let given = arguments.list("params")?.unwrap_or_default();
    let mut note = Note {
        sql: Some(kept(sql)),
        params: (!given.is_empty()).then(|| kept_values(given)),
        ..Note::default()
    };
    let answer = run(gateway, stop, connection, sql, given, &mut note).await;
    Ok(Done { answer, note })
}

async fn run<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    connection: &str,
    sql: &str,
    given: &[Json],
    note: &mut Note,
) -> Result<Map<String, Json>, Refused> {
    let listed = access::find(gateway, connection)?;
    note.connection = Some((listed.id.clone(), listed.name.clone()));
    let params = access::params(given)?;
    let rows = access::read(gateway, stop, &listed, sql, params, Asked::default(), note).await?;
    Ok(rows.json())
}

#[cfg(test)]
mod tests {
    use tabletist_db::agent::{self, Param};

    use super::*;
    use tabletist_access::operations::params;

    #[test]
    fn a_value_is_a_string_a_number_a_boolean_or_null() {
        let given = json!(["it's", 7, -9_223_372_036_854_775_808_i64, 1.5, true, null]);
        assert_eq!(
            params(given.as_array().unwrap()).unwrap(),
            [
                Param::Text("it's".into()),
                Param::Int(7),
                Param::Int(i64::MIN),
                Param::Float(1.5),
                Param::Bool(true),
                Param::Null,
            ]
        );
    }

    #[test]
    fn the_log_keeps_values_whole_or_their_start_and_always_as_json() {
        let short = [json!("it's"), json!(7), Json::Null];
        assert_eq!(kept_values(&short), r#"["it's",7,null]"#);

        // Every letter a quote mark: written as a string it is twice as
        // long, and what is kept still fits.
        let long = [json!("\"".repeat(80_000)), json!("é".repeat(40_000))];
        let whole = Json::Array(long.to_vec()).to_string();
        let kept = kept_values(&long);
        assert!(kept.len() <= agent::MAX_SQL_BYTES, "{}", kept.len());
        let read: Json = serde_json::from_str(&kept).unwrap();
        assert_eq!(read["bytes"], json!(whole.len()));
        let start = read["cut"].as_str().unwrap();
        assert!(
            whole.starts_with(start) && start.len() >= 10_000,
            "{}",
            start.len()
        );
    }

    #[test]
    fn a_value_that_is_none_of_them_is_refused_by_its_position() {
        let cases = [
            (
                json!([1, [2]]),
                "Parameter 2 is a list. A parameter is a string, a number, true, false or null.",
            ),
            (
                json!([{ "a": 1 }]),
                "Parameter 1 is an object. A parameter is a string, a number, true, false or null.",
            ),
            (
                json!([1, 2, 18_446_744_073_709_551_615_u64]),
                "Parameter 3 is a whole number too large to send as one. Send it as a string.",
            ),
        ];
        for (given, said) in cases {
            let refused = params(given.as_array().unwrap()).unwrap_err();
            assert_eq!(refused.code, "invalid_params");
            assert_eq!(refused.message, said);
        }
    }
}
