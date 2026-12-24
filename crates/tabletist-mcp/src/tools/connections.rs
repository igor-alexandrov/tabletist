//! `list_connections`: the connections an agent may use.

use serde_json::{Map, Value as Json};

use super::{Done, Invalid, Note, Tool, schema};
use tabletist_access::Gateway;
use tabletist_access::operations as access;

pub const NAME: &str = "list_connections";

pub fn tool() -> Tool {
    Tool {
        name: NAME,
        title: "List connections",
        description: "The database connections you may use, with what each is and its limits. \
                      Call a connection by its name, exactly as it is written here. A \
                      connection the person has not opened to agents is not listed. \
                      `capabilities` says what you may do on it now, and `execution` how \
                      run_query runs a read: `read_only_transaction` (a read-only \
                      transaction that is rolled back) or `query_job` (BigQuery: a query \
                      job, with no transaction). `hidden` \
                      names the tables you may not read, and `only` the tables you may read \
                      where no others are: a view over a hidden table is hidden with it, and \
                      while anything is hidden so are the system catalogs. `masked` names the \
                      columns you may select but not filter, join, sort or compute on, and \
                      neither may any column of the same name, in any table: each of their \
                      values answers •••, and a view that reads one (on MySQL, any view over \
                      its table) may not be read. `administrator` lists the same keys for \
                      each rule of the person's administrator's policy that hides or masks \
                      anything here: a table is readable only where the person's lists and \
                      every rule's let it be, and a column is masked where any masks it. The \
                      person cannot change the administrator's.",
        input: schema(serde_json::json!({}), &[]),
    }
}

pub fn call<G: Gateway>(gateway: &G, arguments: &Map<String, Json>) -> Result<Done, Invalid> {
    if !arguments.is_empty() {
        return Err(Invalid::Arguments(format!("{NAME} takes no arguments.")));
    }
    let listed = access::connections(gateway);
    let mut answer = Map::new();
    answer.insert(
        "connections".into(),
        Json::Array(listed.iter().map(access::ConnectionInfo::json).collect()),
    );
    Ok(Done {
        answer: Ok(answer),
        note: Note {
            rows: Some(listed.len() as u64),
            ..Note::default()
        },
    })
}
