//! A script of a person's, statement by statement: checked whole by
//! [`crate::sql::clickhouse`] before the first is sent, each sent once and
//! on its own, under `readonly = 1`. ClickHouse keeps nothing between them:
//! no server session is opened, and each names the connection's database.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use super::catalog::{cells, text};
use super::read::{BAD_HEADER, EMPTY_ROW, MAX_HELD, Room, TOO_LARGE};
use super::{ROWS, Session};
use crate::script::statement_failed;
use crate::sql::clickhouse::{check_texts, meaning};
use crate::{
    Error, Result, RowPage, ScriptOutcome, StatementOutcome, StatementResult, StopFlag, Value,
};

/// The most memory that a script's results may hold here together.
const MAX_SCRIPT_HELD: usize = 4 * MAX_HELD;

const SCRIPT_TOO_LARGE: &str = "the script's results together take more memory than Tabletist \
     keeps (256 MiB), so none of this one is shown; run the statement on its own";

/// How long the questions before a script may take.
const ASKING: Duration = Duration::from_secs(15);

/// How long a stopped statement's answer is waited for. Past it the
/// session stops the statement as one left mid-run.
const STOPPING: Duration = Duration::from_secs(5);

/// How often a statement that runs looks whether its run was stopped.
const LOOK: Duration = Duration::from_millis(50);

/// Runs `texts` in their order, keeping `limit` rows of each, until one
/// fails or `stop` is set. What ran before keeps its result.
pub(super) async fn run(
    session: &Session,
    texts: &[String],
    limit: u32,
    stop: &StopFlag,
) -> Result<ScriptOutcome> {
    run_holding(session, texts, limit, stop, MAX_SCRIPT_HELD).await
}

/// [`run`] of a script whose results may hold `left` bytes here together.
pub(super) async fn run_holding(
    session: &Session,
    texts: &[String],
    limit: u32,
    stop: &StopFlag,
    mut left: usize,
) -> Result<ScriptOutcome> {
    let checked = check_texts(texts)?;
    let mut outcome = ScriptOutcome::default();
    if checked.is_empty() {
        return Ok(outcome);
    }
    if stop.is_stopped() {
        outcome.stopped = true;
        return Ok(outcome);
    }
    let names = checked
        .iter()
        .flat_map(|statement| &statement.functions)
        .map(String::as_str)
        .collect();
    match until_stopped(known(session, &names), stop).await {
        Err(Error::Cancelled) => {
            outcome.stopped = true;
            return Ok(outcome);
        }
        known => known?,
    }
    for (statement, typed) in checked.iter().zip(texts) {
        if stop.is_stopped() {
            outcome.results.push(StatementResult {
                elapsed: Duration::ZERO,
                outcome: StatementOutcome::Cancelled,
            });
            outcome.stopped = true;
            break;
        }
        let started = Instant::now();
        let budget = left.min(MAX_HELD);
        let room = Room {
            held: budget,
            cuts: false,
        };
        let ran = session.run_within(|_| statement.sql.clone(), &[], limit, ROWS, room);
        let (done, goes_on) = match until_stopped(ran, stop).await {
            Ok((page, taken)) => {
                left -= taken.held;
                (rows(page), true)
            }
            Err(error) => {
                let position = position(&error).and_then(|at| statement.position(typed, at));
                let error = quiet(error, budget < MAX_HELD);
                (statement_failed(error, position)?, false)
            }
        };
        outcome.results.push(StatementResult {
            elapsed: started.elapsed(),
            outcome: done,
        });
        if !goes_on {
            break;
        }
    }
    Ok(outcome)
}

pub(super) fn rows(page: RowPage) -> StatementOutcome {
    StatementOutcome::Rows {
        columns: page.columns,
        rows: page.rows,
        truncated: page.has_more,
        origins: Vec::new(),
    }
}

/// `asked`'s answer. Once the run was stopped it is waited for a little
/// longer, for the cancel that goes with a stop to end it. Dropped then, it
/// is stopped behind, and the session sends nothing before that.
pub(super) async fn until_stopped<T>(
    asked: impl Future<Output = Result<T>>,
    stop: &StopFlag,
) -> Result<T> {
    let stopped = async {
        while !stop.is_stopped() {
            tokio::time::sleep(LOOK).await;
        }
        tokio::time::sleep(STOPPING).await;
    };
    tokio::select! {
        biased;
        answer = asked => answer,
        () = stopped => Err(Error::Cancelled),
    }
}

/// Asks the server whether the statements mean there what they were checked
/// as: that they run in the connection's database, and that each function
/// is the server's own. A user may make a function of any name that the
/// server does not itself register, `SUM` and `sumIf` among them, and what
/// that one reads was not checked. So each is taken only on the server's
/// word, and refused without it:
///
/// - a listed name, where the server registers it;
/// - another spelling of one, where the server reads that one in any case;
/// - an aggregate and a combinator, where the server has both;
/// - and none that the server lists as a user's.
///
/// That last rests on `system.functions` as this user is shown it: that no
/// row policy hides a row of it, and that nobody makes such a function
/// between this question and the statement. Whoever can do either holds
/// rights to change the server, and could as well change a view that the
/// statement reads.
pub(super) async fn known(session: &Session, names: &BTreeSet<&str>) -> Result<()> {
    let (sql, params) = question(names);
    let most = u32::try_from(params.len()).unwrap_or(u32::MAX - 1) + 1;
    let asked = session.run(|_| sql, &params, most, ROWS);
    let page = tokio::time::timeout(ASKING, asked)
        .await
        .unwrap_or(Err(Error::Timeout))
        .map_err(|error| match error {
            Error::Query { code, .. } => failed(
                code.as_deref(),
                "Tabletist could not ask the server which functions are its own, so nothing was \
                 run",
            ),
            other => quiet(other, false),
        })?;
    if page.has_more {
        return Err(Error::query(NOT_CLICKHOUSE));
    }
    are_known(&page.rows, &session.http.login.database, names)
}

pub(super) const NOT_CLICKHOUSE: &str = "the server did not answer as ClickHouse does";

/// The one statement that asks of `names`, and its parameters. Its rows are
/// what a name is of, the name, whose it is, whether it is read in any
/// case, and whether it is an aggregate.
fn question(names: &BTreeSet<&str>) -> (String, Vec<String>) {
    let mut functions: BTreeSet<&str> = names.clone();
    let mut combinators = BTreeSet::new();
    for means in names.iter().filter_map(|name| meaning(name)) {
        functions.insert(means.base);
        combinators.extend(means.combinators);
    }
    let mut sql = "SELECT 'database' AS of, currentDatabase() AS called, '' AS made_by, \
                   '' AS any_case, '' AS aggregate"
        .to_owned();
    let mut params: Vec<String> = Vec::new();
    let mut listed = |wanted: BTreeSet<&str>| {
        let places: Vec<String> = wanted
            .into_iter()
            .map(|name| {
                params.push(name.to_owned());
                format!("{{p{}:String}}", params.len())
            })
            .collect();
        places.join(", ")
    };
    if !functions.is_empty() {
        sql.push_str(&format!(
            " UNION ALL SELECT 'function', name, toString(origin), toString(case_insensitive), \
             toString(is_aggregate) FROM system.functions WHERE name IN ({})",
            listed(functions)
        ));
    }
    if !combinators.is_empty() {
        sql.push_str(&format!(
            " UNION ALL SELECT 'combinator', name, '', '', '' \
             FROM system.aggregate_function_combinators WHERE name IN ({})",
            listed(combinators)
        ));
    }
    (sql, params)
}

fn are_known(rows: &[Vec<Value>], wanted: &str, names: &BTreeSet<&str>) -> Result<()> {
    let mut database = None;
    // Each of the server's own, whether any case is it, and whether it is
    // an aggregate.
    let mut own = BTreeMap::new();
    let mut combinators = BTreeSet::new();
    for row in rows {
        let [of, called, made_by, any_case, aggregate] = cells(row)?;
        let called = text(called)?;
        match text(of)?.as_str() {
            "database" => database = Some(called),
            "combinator" => {
                combinators.insert(called);
            }
            "function" if text(made_by)? == "System" => {
                own.insert(called, (text(any_case)? == "1", text(aggregate)? == "1"));
            }
            // Ours to say, and not the server's word: one of those asked of.
            "function" => {
                let of = match meaning(&called) {
                    Some(means) => format!(" in the place of ClickHouse's {}", means.base),
                    None => String::new(),
                };
                return Err(Error::query(format!(
                    "it calls a function that a user made on this server{of}, which \
                     Tabletist does not run; nothing was run"
                )));
            }
            _ => return Err(Error::query(NOT_CLICKHOUSE)),
        }
    }
    let Some(database) = database else {
        return Err(Error::query(NOT_CLICKHOUSE));
    };
    if !wanted.is_empty() && database != *wanted {
        return Err(Error::query(
            "the server runs statements in another database than the connection's, so nothing \
             was run",
        ));
    }
    for name in names {
        let Some(means) = meaning(name) else {
            return Err(Error::query("a function was not checked; nothing was run"));
        };
        let base = means.base;
        let Some((any_case, aggregate)) = own.get(base) else {
            return Err(Error::query(format!(
                "this server has no function {base} of its own; nothing was run"
            )));
        };
        if means.respelt && !any_case {
            return Err(Error::query(format!(
                "ClickHouse reads the function {base} in these letters alone; nothing was run"
            )));
        }
        let combines = |part: &&str| combinators.contains(*part);
        if !means.combinators.is_empty() && !(*aggregate && means.combinators.iter().all(combines))
        {
            return Err(Error::query(format!(
                "this server does not say that {base}{} is its own function; nothing was run",
                means.combinators.concat()
            )));
        }
    }
    Ok(())
}

/// Where the server says a statement's syntax fails: the 1-based byte.
fn position(error: &Error) -> Option<usize> {
    let Error::Query { code, message, .. } = error else {
        return None;
    };
    let said = message.strip_prefix("Code: 62. DB::Exception: ")?;
    let said = said.strip_prefix("Syntax error: failed at position ")?;
    let digits = said.split(|c: char| !c.is_ascii_digit()).next()?;
    (code.as_deref() == Some("62"))
        .then(|| digits.parse().ok())
        .flatten()
}

pub(super) fn failed(code: Option<&str>, message: &str) -> Error {
    let code = code.filter(|code| code.len() <= 6).map(str::to_owned);
    let message = match &code {
        Some(code) => format!("{message} (error {code})"),
        None => message.to_owned(),
    };
    Error::Query {
        code,
        message,
        detail: None,
        hint: None,
        named: Box::default(),
    }
}

/// `error` in our words: the server's repeat the statement, and may hold a
/// value of a table. `shared` where the script's results before it left
/// less than one may hold.
pub(super) fn quiet(error: Error, shared: bool) -> Error {
    let code = match error {
        Error::Query { message, .. } if message == TOO_LARGE && shared => {
            return Error::query(SCRIPT_TOO_LARGE);
        }
        Error::Query { message, .. }
            if [TOO_LARGE, EMPTY_ROW, BAD_HEADER].contains(&message.as_str()) =>
        {
            return Error::query(message);
        }
        Error::Query { code, .. } => code,
        other => return super::check::quiet(other),
    };
    failed(
        code.as_deref(),
        match code.as_deref() {
            None => "the server did not answer with a result",
            Some("62") => "ClickHouse cannot read the statement: its syntax is wrong",
            Some("46") => "ClickHouse does not know a function of the statement",
            Some("47") => "ClickHouse does not know a column or a name of the statement",
            Some("60") => "the server has no such table or view, or does not show it to this user",
            Some("81") => "the server has no such database, or does not show it to this user",
            Some("497") => "the user may not read something that the statement reads",
            Some("42") => "a function of the statement has too few or too many arguments",
            Some("35" | "36" | "43" | "44") => {
                "a function of the statement cannot take such an argument"
            }
            Some("53" | "70" | "386") => "the statement mixes types that do not go together",
            Some("6" | "27" | "38" | "41" | "72") => {
                "the statement reads a text as a number or a date that it is not"
            }
            Some("153") => "the statement divides by zero",
            Some("184") => "an aggregate function stands where none may",
            Some("215") => "a column is neither in GROUP BY nor in an aggregate function",
            Some("207" | "352") => "a name or a join of the statement can be read in two ways",
            Some("241") => "the statement needs more memory than the server gives it",
            Some("160") => "the statement takes longer than the user's settings profile allows",
            Some("158" | "191" | "307" | "396") => {
                "the statement reads or returns more than the user's settings profile allows"
            }
            Some("164" | "452") => {
                "the user's settings profile refuses the settings Tabletist reads with"
            }
            Some("202") => "the server runs too many statements at once; try again",
            Some(_) => "ClickHouse could not run the statement",
        },
    )
}

#[cfg(test)]
mod tests;
