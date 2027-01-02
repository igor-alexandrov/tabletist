//! A program's read. Its text was checked ([`crate::agent::clickhouse`]),
//! and what the text cannot say is asked of the server before it is sent:
//! what stands behind each name that may be a table's, what those tables
//! compute as they are read, whose the functions are, and what the server
//! makes of a float. Each answer but one that allows the read refuses it.
//!
//! Only a table that keeps its own rows is read. A view, and a table whose
//! engine reads another table, a file, a queue or another server, reads
//! there by the server's grants, which a person may trust and which say
//! nothing to a program.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use tokio::time::Instant;

use super::catalog::{cells, text};
use super::http::TOO_LONG;
use super::read::{Room, TOO_LARGE};
use super::types::Width;
use super::{AT_THE_END, Counted, ROWS, Session, script};
use crate::agent::clickhouse::{Bits, Checked, kept};
use crate::agent::{Limits, MAX_ANSWER_HELD, ParamFault, Refusal};
use crate::{
    Dialect, Error, MAX_COLUMNS_LISTED, Result, RowPage, ScriptOutcome, StatementResult, StopFlag,
    Value,
};

const DIALECT: Dialect = Dialect::ClickHouse;

/// The most names of a statement that are asked about.
const MAX_NAMES: usize = 64;

/// How long past a statement's time its end is waited for: the server ends
/// it by its own clock, and says so.
const ENDING: Duration = Duration::from_secs(1);

/// How long past that time the tables may be asked about once more.
const AGAIN: Duration = Duration::from_millis(1_500);

/// Runs `read` within `limits`. The time is of all of it: the questions
/// before the statement take theirs of it.
pub(super) async fn run(
    session: &Session,
    read: &Checked,
    limits: Limits,
    stop: &StopFlag,
) -> Result<ScriptOutcome> {
    let mut outcome = ScriptOutcome::default();
    if stop.is_stopped() {
        outcome.stopped = true;
        return Ok(outcome);
    }
    let deadline = Instant::now() + limits.timeout.max(Duration::from_millis(1));
    let asked = tokio::time::timeout_at(deadline, asked(session, read, limits.rows));
    let (caps, before) = match script::until_stopped(flat(asked), stop).await {
        Err(Error::Cancelled) => {
            outcome.stopped = true;
            return Ok(outcome);
        }
        before => before?,
    };

    let started = Instant::now();
    let left = deadline.saturating_duration_since(started);
    if left.is_zero() {
        return Err(Error::Timeout);
    }
    let capped = caps.within(limits.rows, left)?;
    let settings = capped.settings();
    let values: Vec<Option<&str>> = read.values.iter().map(Option::as_deref).collect();
    let sql = read.statement.sql.clone();
    let ran = tokio::time::timeout_at(
        deadline + ENDING,
        session.run_within(|_| sql, &values, capped.keep, &settings, CUT),
    );
    let (mut page, taken) = match script::until_stopped(flat(ran), stop).await {
        Ok(answer) => answer,
        // By whoever holds `stop`; at the server, it was somebody else.
        Err(Error::Cancelled) if stop.is_stopped() => {
            outcome.stopped = true;
            return Ok(outcome);
        }
        Err(Error::Cancelled) => {
            return Err(Error::query("the statement was stopped at the server"));
        }
        // One past its time here is stopped behind, before the session
        // sends anything more.
        Err(error) => return Err(failure(error)),
    };
    capped.keep_within(&mut page, taken.counted)?;
    let elapsed = started.elapsed();
    if !read.tables.is_empty() {
        let after = tokio::time::timeout_at(deadline + AGAIN, Held::ask(session, read));
        match script::until_stopped(flat(after), stop).await {
            Ok(after) if after == before => {}
            Ok(_) => return Err(Error::query(CHANGED)),
            Err(Error::Cancelled) => {
                outcome.stopped = true;
                return Ok(outcome);
            }
            Err(error) => return Err(error),
        }
    }
    outcome.results.push(StatementResult {
        elapsed,
        outcome: script::rows(page),
    });
    Ok(outcome)
}

const CHANGED: &str = "a table of the statement was changed while it was read, so its answer is \
     not given; run it again";

/// `error` in our words: the server's repeat the statement and hold values.
fn failure(error: Error) -> Error {
    match error {
        Error::Query { message, .. } if message == TOO_LONG => {
            Error::query("the statement and its values are longer than one request takes")
        }
        Error::Query { message, .. } if message == TOO_LARGE => Error::query(
            "one row of the answer is larger than an answer may be; ask for fewer columns or \
             shorter values",
        ),
        error => script::quiet(error, false),
    }
}

/// The answer of what had a time of its own.
async fn flat<T>(
    timed: impl Future<Output = std::result::Result<Result<T>, tokio::time::error::Elapsed>>,
) -> Result<T> {
    timed.await.unwrap_or(Err(Error::Timeout))
}

/// A program's answer: the rows that fit, and that there were more.
const CUT: Room = Room {
    held: MAX_ANSWER_HELD,
    cuts: true,
};

/// A question's answer, which is whole or none.
const WHOLE: Room = Room {
    held: MAX_ANSWER_HELD,
    cuts: false,
};

/// What the user's own settings let a statement take and give; 0 is no
/// limit.
#[derive(Debug, PartialEq)]
struct Caps {
    seconds: f64,
    rows: u64,
    bytes: u64,
}

/// What the statement is sent with: the lower of each cap and the caller's.
#[derive(Debug, PartialEq)]
struct Capped {
    seconds: String,
    /// For the server, which ends the result after the block of rows that
    /// passes it. It cuts the rows of the answer alone: what the statement
    /// computes them from stays whole. One more than is kept, where the
    /// user's own cap allows that.
    most_rows: String,
    most_bytes: String,
    /// The rows kept.
    keep: u32,
    bytes: u64,
}

impl Caps {
    /// Asked with none of the settings that are asked about, for an answer
    /// of at most `most` rows.
    ///
    /// The server says 0 for a profile's `limit` wherever it is asked, and
    /// keeps to it all the same. So it is told by what comes: a row for
    /// each that may be wanted, of which the first has the other settings.
    /// That `limit` cuts each part of a UNION or an EXCEPT on its own, which
    /// makes another answer: it is kept as a cap on the rows of the whole.
    async fn ask(session: &Session, most: u32) -> Result<Self> {
        let wanted = u64::from(most) + 1;
        let sql = format!(
            "SELECT if(number = 0, concat(toString(getSetting('max_execution_time')), ' ', \
             toString(getSetting('max_result_rows')), ' ', \
             toString(getSetting('max_result_bytes'))), '') FROM numbers({wanted})"
        );
        // A cap that is met here ends the rows as `limit` does.
        let settings = [("offset", "0"), ("result_overflow_mode", "break")];
        let keep = u32::try_from(wanted).unwrap_or(most);
        let page = session
            .run_within(|_| sql, &[], keep, &settings, CUT)
            .await
            .map_err(|error| unanswered(error, "what the user's settings profile allows"))?
            .0;
        let mut said = None;
        for row in &page.rows {
            let [cell] = cells(row)?;
            let cell = text(cell)?;
            if !cell.is_empty() && said.replace(cell).is_some() {
                return Err(Error::query(script::NOT_CLICKHOUSE));
            }
        }
        let said = said.ok_or_else(|| Error::query(script::NOT_CLICKHOUSE))?;
        let [seconds, rows, bytes] = said.split(' ').collect::<Vec<_>>()[..] else {
            return Err(Error::query(script::NOT_CLICKHOUSE));
        };
        let unread = |_| Error::query("the user's settings profile has a limit that is no number");
        let own: u64 = rows.parse().map_err(unread)?;
        let came = page.rows.len() as u64;
        let limit = (came < wanted && !page.has_more).then_some(came);
        Ok(Self {
            seconds: seconds.parse().map_err(|_| {
                Error::query("the user's settings profile has a time that is no number")
            })?,
            rows: limit
                .into_iter()
                .chain((own > 0).then_some(own))
                .min()
                .unwrap_or(0),
            bytes: bytes.parse().map_err(unread)?,
        })
    }

    /// An error where no time is left: a time of 0 would be no limit.
    fn within(&self, rows: u32, left: Duration) -> Result<Capped> {
        let least = |own: u64, ours: u64| match own {
            0 => ours,
            own => own.min(ours),
        };
        // Down to the microsecond, which is as fine as the server keeps it:
        // never more than what is left, nor than the user's own.
        let left = u64::try_from(left.as_micros()).unwrap_or(u64::MAX);
        let micros = match self.seconds > 0.0 {
            true => left.min((self.seconds * 1e6).floor() as u64),
            false => left,
        };
        if micros == 0 {
            return Err(Error::Timeout);
        }
        let most = least(self.rows, u64::from(rows) + 1);
        let bytes = least(self.bytes, MAX_ANSWER_HELD as u64);
        Ok(Capped {
            seconds: format!("{}.{:06}", micros / 1_000_000, micros % 1_000_000),
            most_rows: most.to_string(),
            most_bytes: bytes.to_string(),
            keep: u32::try_from(most).unwrap_or(rows).min(rows),
            bytes,
        })
    }
}

impl Capped {
    fn settings(&self) -> Vec<(&str, &str)> {
        let own = [
            ("max_execution_time", self.seconds.as_str()),
            ("max_result_rows", self.most_rows.as_str()),
            ("max_result_bytes", self.most_bytes.as_str()),
            ("result_overflow_mode", "break"),
            AT_THE_END,
            // They would be written before the end, and the count with them.
            ("send_progress_in_http_headers", "0"),
        ];
        ROWS.iter().copied().chain(own).collect()
    }

    /// Leaves in `page` the rows whose values are within the cap on bytes.
    /// The server ends an answer after the block of rows that passes its
    /// cap and sends that block whole, which the user's own lower cap was
    /// to keep from them.
    fn keep_within(&self, page: &mut RowPage, counted: Option<Counted>) -> Result<()> {
        if !self.cut(counted)? {
            return Ok(());
        }
        page.has_more = true;
        // All that came is within it, and more rows were asked than kept.
        if counted.is_some_and(|counted| counted.bytes <= self.bytes) {
            return Ok(());
        }
        let came = page.rows.len();
        let mut left = self.bytes;
        let widths: Vec<Width> = page
            .columns
            .iter()
            .map(|column| Width::of(&column.type_name))
            .collect();
        let fit = page.rows.iter().take_while(|row| {
            let sizes = row
                .iter()
                .zip(&widths)
                .map(|(value, width)| size(value, *width));
            let size = sizes.fold(0, u64::saturating_add);
            left.checked_sub(size)
                .inspect(|less| left = *less)
                .is_some()
        });
        let fit = fit.count();
        if fit == 0 && came > 0 {
            return Err(Error::query(NONE_FITS));
        }
        page.rows.truncate(fit);
        Ok(())
    }

    /// Whether the server may have cut the answer. It does not say so
    /// itself: where its count passes a cap, it is taken to have.
    fn cut(&self, counted: Option<Counted>) -> Result<bool> {
        let Some(counted) = counted else {
            return Err(Error::query(
                "the server did not say how much it answered, so what came may be a part and is \
                 not given",
            ));
        };
        Ok(counted.rows > u64::from(self.keep) || counted.bytes > self.bytes)
    }
}

const NONE_FITS: &str = "one row of the answer is larger than the user's settings profile or \
     Tabletist lets an answer be; ask for fewer columns or shorter values";

/// The bytes the server may count for a value of a column of `width`.
fn size(value: &Value, width: Width) -> u64 {
    let text = match value {
        Value::Text(text) => text.len(),
        Value::Bytes(bytes) => bytes.len(),
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => 0,
    };
    width.bytes(text)
}

/// A question of ours, with `params` for its slots: its answer is whole.
async fn ask(
    session: &Session,
    sql: String,
    params: &[Option<String>],
    most: u32,
) -> Result<RowPage> {
    let params: Vec<Option<&str>> = params.iter().map(Option::as_deref).collect();
    let asked = session.run_within(|_| sql, &params, most, ROWS, WHOLE);
    asked.await.map(|(page, _)| page)
}

/// Everything that is asked before the statement is sent.
async fn asked(session: &Session, read: &Checked, rows: u32) -> Result<(Caps, Held)> {
    if read.tables.len() > MAX_NAMES {
        return Err(refused(format!(
            "A statement that names more than {MAX_NAMES} tables"
        )));
    }
    let caps = Caps::ask(session, rows).await?;
    let held = Held::ask(session, read).await?;
    let computed = held.allows(read)?;
    held.is_shown_whole(session, read).await?;
    let functions = read.statement.functions.iter().chain(&computed);
    script::known(session, &functions.map(String::as_str).collect()).await?;
    reads_as_written(session, read).await?;
    Ok((caps, held))
}

fn refused(what: impl Into<String>) -> Error {
    Error::Agent(Refusal::NotAllowed(what.into()))
}

/// What the server keeps behind the names of a statement.
#[derive(Debug, PartialEq)]
struct Held {
    /// The database that a name without one is of.
    database: String,
    /// The engine of each database that is named.
    databases: BTreeMap<String, String>,
    tables: BTreeMap<(String, String), Kept>,
}

/// A table, as far as a read of it depends on it.
#[derive(Debug, Default, PartialEq)]
struct Kept {
    engine: String,
    /// With what the engine was given.
    made: String,
    /// Another for each table made, and for each change of one.
    identity: String,
    /// Its keys, which the server computes to leave parts out.
    keys: [String; 4],
    /// The columns that have an expression: what it is for, and itself.
    computed: BTreeMap<String, (String, String)>,
}

impl Held {
    async fn ask(session: &Session, read: &Checked) -> Result<Self> {
        let (sql, params) = question(read);
        let most = MAX_COLUMNS_LISTED + 1;
        let page = ask(session, sql, &params, most)
            .await
            .map_err(|error| unanswered(error, "what the statement's tables are"))?;
        if page.has_more {
            return Err(refused(
                "A statement over tables of so many computed columns",
            ));
        }
        Self::read(&page)
    }

    fn read(page: &RowPage) -> Result<Self> {
        let mut database = None;
        let mut databases = BTreeMap::new();
        let mut tables: BTreeMap<_, Kept> = BTreeMap::new();
        for row in &page.rows {
            let row: [&Value; 10] = cells(row)?;
            let mut said = Vec::with_capacity(row.len());
            for cell in row {
                said.push(text(cell)?);
            }
            let Ok([of, one, two, three, four, five, six, seven, eight, nine]) =
                <[String; 10]>::try_from(said)
            else {
                return Err(Error::query(script::NOT_CLICKHOUSE));
            };
            match of.as_str() {
                "here" => database = Some(one),
                "database" => {
                    databases.insert(one, two);
                }
                "table" => {
                    let table = tables.entry((one, two)).or_default();
                    table.engine = three;
                    table.made = four;
                    table.identity = five;
                    table.keys = [six, seven, eight, nine];
                }
                "column" => {
                    let table = tables.entry((one, two)).or_default();
                    table.computed.insert(three, (four, five));
                }
                _ => return Err(Error::query(script::NOT_CLICKHOUSE)),
            }
        }
        let Some(database) = database else {
            return Err(Error::query(script::NOT_CLICKHOUSE));
        };
        Ok(Self {
            database,
            databases,
            tables,
        })
    }

    /// Each name of the statement with its database, and whether it must
    /// be a table. A name that a common table expression has too need not
    /// be, and is asked about as any other: no scope is told apart.
    fn names<'a>(
        &'a self,
        read: &'a Checked,
    ) -> impl Iterator<Item = ((String, String), bool)> + 'a {
        read.tables.iter().map(|table| {
            let database = table.database.as_ref().unwrap_or(&self.database);
            let name = (database.clone(), table.name.clone());
            (name, table.certain && !table.shadowed)
        })
    }

    /// The functions that the tables compute with as they are read, where
    /// each of the tables may be.
    fn allows(&self, read: &Checked) -> Result<BTreeSet<String>> {
        let mut functions = BTreeSet::new();
        for (name, is_table) in self.names(read) {
            let engine = self.databases.get(&name.0);
            if !engine.is_some_and(|engine| lists_its_tables(engine)) {
                return Err(refused(format!(
                    "{}, whose database the server does not show this user or keeps elsewhere,",
                    written(&name)
                )));
            }
            match self.tables.get(&name) {
                Some(table) => functions.extend(table.allowed(&name)?),
                None if is_table => {
                    return Err(Error::query(format!(
                        "the server has no table {}, or does not show it to this user",
                        written(&name)
                    )));
                }
                None => {}
            }
        }
        Ok(functions)
    }

    /// Refuses a read where the server may hold more back than it said:
    /// it leaves out of its lists what the user may not see, and a list
    /// that is silent of a table or a column proves nothing then.
    async fn is_shown_whole(&self, session: &Session, read: &Checked) -> Result<()> {
        let mut grants = BTreeSet::new();
        let mut names = BTreeSet::new();
        for (name, _) in self.names(read) {
            let what = match self.tables.get(&name) {
                // It has one column and no secret, and needs no grant.
                Some(table) if table.engine == ONE => continue,
                Some(_) => "SHOW COLUMNS",
                None => "SHOW TABLES",
            };
            grants.insert(format!("{what} ON {}", written(&name)));
            names.insert(written(&name));
        }
        if grants.is_empty() {
            return Ok(());
        }
        let list = |of: BTreeSet<String>| of.into_iter().collect::<Vec<_>>().join(", ");
        // It says 1 where the user has every one of them.
        let sql = format!("CHECK GRANT {}", list(grants));
        let is_shown = match session.run(|_| sql, &[], 1, ROWS).await {
            Ok(page) => page.rows == [[Value::Int(1)]],
            // SYNTAX_ERROR: a server before 24.10 has no such question.
            Err(Error::Query {
                code: Some(code), ..
            }) if code == "62" => false,
            Err(error) => return Err(unanswered(error, "what it shows this user")),
        };
        if is_shown {
            return Ok(());
        }
        Err(refused(format!(
            "{}, where the server does not say that it shows this user every table and column \
             (ClickHouse 24.10 or later does, to a user with SHOW on them),",
            list(names)
        )))
    }
}

impl Kept {
    /// The functions it computes with, where a program may read it.
    fn allowed(&self, name: &(String, String)) -> Result<BTreeSet<String>> {
        let (database, table) = name;
        let is_one = database == "system" && table == "one" && self.engine == ONE;
        if !is_one && !keeps_its_rows(&self.engine) {
            return Err(refused(match database.as_str() {
                "system" => format!("{}, a table of the server's own,", written(name)),
                _ => format!(
                    "{}, which is a view or may read another table, a file or another server \
                     (its engine is {}),",
                    written(name),
                    self.engine
                ),
            }));
        }
        // A disk that the table itself describes may be another server's.
        if self.made.contains("disk = ") {
            return Err(refused(format!(
                "{}, which names a disk of its own,",
                written(name)
            )));
        }
        let mut functions = BTreeSet::new();
        let columns = self.computed.values().filter_map(|(kind, expression)| {
            // No read has an EPHEMERAL column, and one with nothing of its
            // own is written so.
            let is_bare = kind == "EPHEMERAL" && expression.starts_with("defaultValueOfTypeName('");
            (!is_bare && !expression.is_empty()).then_some(expression)
        });
        let keys = self.keys.iter().filter(|key| !key.is_empty());
        for expression in columns.chain(keys) {
            let Some(called) = kept(expression) else {
                return Err(refused(format!(
                    "{}, which has a column or a key computed in a way that Tabletist does not \
                     check,",
                    written(name)
                )));
            };
            functions.extend(called);
        }
        Ok(functions)
    }
}

/// The engine of `system.one`.
const ONE: &str = "SystemOne";

/// Whether a database of `engine` has its tables on this server and lists
/// each: one that stands for another server's asks there for them, and may
/// be left out of the lists.
fn lists_its_tables(engine: &str) -> bool {
    ["Atomic", "Ordinary", "Replicated", "Shared", "Memory"].contains(&engine)
}

/// Whether a table of `engine` keeps the rows it answers with. Each that
/// does is named: a new engine is none of them until it is.
fn keeps_its_rows(engine: &str) -> bool {
    let of_parts = engine
        .strip_prefix("Replicated")
        .or_else(|| engine.strip_prefix("Shared"))
        .unwrap_or(engine);
    [
        "MergeTree",
        "ReplacingMergeTree",
        "SummingMergeTree",
        "AggregatingMergeTree",
        "CollapsingMergeTree",
        "VersionedCollapsingMergeTree",
        "CoalescingMergeTree",
        "GraphiteMergeTree",
    ]
    .contains(&of_parts)
        || ["Memory", "Log", "TinyLog", "StripeLog"].contains(&engine)
}

fn written((database, name): &(String, String)) -> String {
    format!(
        "{}.{}",
        DIALECT.quote_ident(database),
        DIALECT.quote_ident(name)
    )
}

/// The one statement that asks about the names of `read`, and its
/// parameters. Each row says first what it is of.
fn question(read: &Checked) -> (String, Vec<Option<String>>) {
    let mut sql = "SELECT 'here' AS a, currentDatabase() AS b, \
                   '' AS c, '' AS d, '' AS e, '' AS f, \
                   '' AS g, '' AS h, '' AS i, '' AS j"
        .to_owned();
    let mut params: Vec<Option<String>> = Vec::new();
    let mut slot = |text: &str| {
        params.push(Some(text.to_owned()));
        format!("{{p{}:String}}", params.len())
    };
    // By each column's name in the two lists.
    let mut databases = Vec::new();
    let mut tables = Vec::new();
    let mut columns = Vec::new();
    for table in &read.tables {
        let database = match &table.database {
            Some(database) => slot(database),
            None => "currentDatabase()".to_owned(),
        };
        let name = slot(&table.name);
        databases.push(database.clone());
        tables.push(format!("(database = {database} AND name = {name})"));
        columns.push(format!("(database = {database} AND table = {name})"));
    }
    if !tables.is_empty() {
        sql.push_str(&format!(
            " UNION ALL SELECT 'database', name, engine, '', '', '', '', '', '', '' \
             FROM system.databases WHERE name IN ({})",
            databases.join(", ")
        ));
        sql.push_str(&format!(
            " UNION ALL SELECT 'table', database, name, engine, engine_full, \
             concat(toString(uuid), ' ', toString(metadata_modification_time)), sorting_key, \
             partition_key, sampling_key, primary_key FROM system.tables \
             WHERE NOT is_temporary AND ({})",
            tables.join(" OR ")
        ));
        sql.push_str(&format!(
            " UNION ALL SELECT 'column', database, table, name, toString(default_kind), \
             default_expression, '', '', '', '' FROM system.columns \
             WHERE default_kind != '' AND ({})",
            columns.join(" OR ")
        ));
    }
    (sql, params)
}

/// Asks the server, at once, what it makes of the floats and the times
/// among the values: it reads some floats as the number beside them, the
/// largest as infinity, and a time that its zone's clocks skip as another.
async fn reads_as_written(session: &Session, read: &Checked) -> Result<()> {
    if read.floats.is_empty() && read.moments.is_empty() {
        return Ok(());
    }
    // Each value that is asked about is sent once, for all of its types.
    let mut params = Vec::new();
    let mut slots = BTreeMap::new();
    let mut slot = |position: usize| {
        *slots.entry(position).or_insert_with(|| {
            params.push(read.values.get(position - 1).cloned().flatten());
            params.len()
        })
    };
    let mut asked = Vec::with_capacity(read.floats.len() + read.moments.len());
    for float in &read.floats {
        let slot = slot(float.position);
        asked.push(match float.bits {
            Bits::Single(_) => {
                format!("toString(reinterpretAsUInt32({{p{slot}:Float32}}))")
            }
            Bits::Double(_) => {
                format!("toString(reinterpretAsUInt64({{p{slot}:Float64}}))")
            }
        });
    }
    for moment in &read.moments {
        let slot = slot(moment.position);
        asked.push(format!("toString({{p{slot}:{}}})", moment.type_name));
    }
    let sql = format!("SELECT {}", asked.join(", "));
    let page = ask(session, sql, &params, 1)
        .await
        .map_err(|error| unanswered(error, "how it reads the values"))?;
    let [row] = page.rows.as_slice() else {
        return Err(Error::query(script::NOT_CLICKHOUSE));
    };
    if row.len() != asked.len() {
        return Err(Error::query(script::NOT_CLICKHOUSE));
    }
    let (floats, moments) = row.split_at(read.floats.len());
    // Compare here so even the bit pattern of the value stays out of SQL.
    for (float, answered) in read.floats.iter().zip(floats) {
        let (family, expected) = match float.bits {
            Bits::Single(bits) => ("Float32", bits.to_string()),
            Bits::Double(bits) => ("Float64", bits.to_string()),
        };
        if text(answered)? != expected {
            return Err(not_held(float.position, family));
        }
    }
    for (moment, answered) in read.moments.iter().zip(moments) {
        let sent = read.values.get(moment.position - 1).cloned().flatten();
        let answered = text(answered)?;
        if sent.as_deref().map(without_zeros) != Some(without_zeros(&answered)) {
            return Err(not_held(moment.position, moment.family));
        }
    }
    Ok(())
}

/// A time without the zeros that end its second's fraction, nor a point
/// with nothing after it: the server writes each digit its type has.
fn without_zeros(moment: &str) -> &str {
    match moment.contains('.') {
        true => moment.trim_end_matches('0').trim_end_matches('.'),
        false => moment,
    }
}

fn not_held(position: usize, family: &'static str) -> Error {
    let fault = ParamFault::SlotDoesNotHold { position, family };
    Error::Agent(Refusal::InvalidParams(fault))
}

/// A question's own failure, in our words.
fn unanswered(error: Error, what: &str) -> Error {
    match error {
        Error::Query { code, .. } => script::failed(
            code.as_deref(),
            &format!("Tabletist could not ask the server {what}, so nothing was run"),
        ),
        other => script::quiet(other, false),
    }
}

#[cfg(test)]
mod tests;
