//! Ask, in a SQL editor: the field the person types a request in, the
//! request as it goes to the backend, and the statement the assistant
//! answers with, which lands after the statement the cursor was in as a
//! block to accept, to accept and run, or to discard. The schema goes
//! with a request, never a row; the key is the backend's.

use std::time::Instant;

use tabletist_db::agent::{Refusal, Source, Sources};
use tabletist_db::{ObjectKind, ObjectRef};

use super::App;
use crate::approvals::{Audience, Edit};
use crate::assistant::ask::Answer;
use crate::assistant::context;
use crate::assistant::knowledge::{Allowed, Knowledge, Provider, Published};
use crate::backend::{
    AskAnswered, AskFailure, AskJob, AssistantCommand, Command, Previewed, RequestId, SessionId,
    TestFailed,
};
use crate::i18n::gettext;
use crate::json_part::Engine;
use crate::managed::Managed;
use crate::model::{
    Action, Ask, AskPhase, ConnTabId, Landing, SentTo, SqlTab, Suggestion, TabId, WhatIsSent,
    Workspace,
};
use crate::settings::Settings;

/// The engine's name as the person reads it.
fn engine_name(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => "PostgreSQL",
        // A server that has not said which of the two it is: the dialect
        // the app speaks to it.
        Engine::MySql | Engine::MySqlOrMariaDb => "MySQL",
        Engine::MariaDb => "MariaDB",
        Engine::Sqlite => "SQLite",
        Engine::BigQuery => "BigQuery",
        Engine::DuckDb => "DuckDB",
        Engine::ClickHouse => "ClickHouse",
    }
}

/// The version in what a server named itself (`SQLite 3.46.0`), without
/// the engine's name before it. None where it named no version.
fn version_of(named: &str, engine: &str) -> Option<String> {
    let version = named.strip_prefix(engine).unwrap_or(named).trim();
    (!version.is_empty()).then(|| version.to_owned())
}

/// Whether Ask is offered on `workspace`: where the assistant is on, and
/// the assistant may write the connection's SQL (not Redis's or
/// ClickHouse's). The toolbar's button, the
/// key, quick open's command and the field all ask this.
pub(crate) fn offered(settings: &Settings, workspace: &Workspace) -> bool {
    settings.ai_enabled && workspace.driver.program_dialect().is_some()
}

/// What of `sql`'s script goes with a request, and names its tables: all
/// of it, but in a saved query's editor, whose SQL is the library's and
/// never goes.
fn script_of(sql: &SqlTab) -> &str {
    match sql.query {
        Some(_) => "",
        None => &sql.text,
    }
}

/// What the tree has listed on a connection, as a request reads it.
pub(crate) struct Listed {
    /// The schema bare names are read in.
    pub home: String,
    /// Its tables and views, the home schema's first and the other
    /// schemas' after them, by name.
    pub known: Vec<(ObjectRef, ObjectKind)>,
}

/// The schema bare names are read in on `workspace`'s connection.
fn home_of(workspace: &Workspace) -> String {
    workspace
        .bare_schema()
        .map(str::to_owned)
        .or_else(|| {
            let schemas = workspace.tree.schemas.value.as_ref()?;
            crate::model::first_schema(schemas, &workspace.spec.database)
        })
        .unwrap_or_default()
}

impl Listed {
    pub fn of(workspace: &Workspace) -> Self {
        let home = home_of(workspace);
        let mut schemas: Vec<&String> = workspace.tree.nodes.keys().collect();
        schemas.sort_by_key(|schema| (schema.as_str() != home, schema.as_str()));
        let mut known = Vec::new();
        for schema in schemas {
            let objects = workspace.tree.nodes[schema].objects.value.iter().flatten();
            known.extend(objects.map(|object| (ObjectRef::new(schema, &object.name), object.kind)));
        }
        Self { home, known }
    }

    /// Every name listed: what goes with a request beside its tables.
    pub fn names(&self) -> Vec<ObjectRef> {
        let known = self.known.iter();
        known.map(|(object, _)| object.clone()).collect()
    }

    /// The tables `line` and `script` name, the line's first: the ones
    /// whose columns a request for `line` sends, and the ones the field's
    /// Context line shows while the line is typed.
    /// A table `sources` hide by its name is among them, for the session
    /// to note as left out, and takes no other's place among the most
    /// that go.
    pub fn named(
        &self,
        line: &str,
        script: &str,
        sources: &Sources,
    ) -> Vec<(ObjectRef, ObjectKind)> {
        let counts = |object: &ObjectRef| !sources.hides_by_name(&object.schema, &object.name);
        context::tables(line, script, &self.names(), counts)
            .into_iter()
            .filter_map(|object| {
                let mut known = self.known.iter();
                known.find(|(known, _)| *known == object).cloned()
            })
            .collect()
    }

    /// The tables whose columns a request for `line` sends: the ones the
    /// person `added` first, in the order they were added, then the ones
    /// `line` and `script` name (`named`). No more than
    /// [`context::MAX_TABLES`] that `sources` do not hide go, so an added
    /// table is never the one dropped. One added that the tree no longer
    /// lists is left out.
    pub fn chosen(
        &self,
        added: &[ObjectRef],
        line: &str,
        script: &str,
        sources: &Sources,
    ) -> Vec<(ObjectRef, ObjectKind)> {
        let counts = |object: &ObjectRef| !sources.hides_by_name(&object.schema, &object.name);
        let added = added.iter().filter_map(|object| {
            let mut known = self.known.iter();
            known.find(|(known, _)| known == object).cloned()
        });
        let named = self.named(line, script, sources).into_iter();
        let mut chosen: Vec<(ObjectRef, ObjectKind)> = Vec::new();
        let mut counted = 0;
        for (object, kind) in added.chain(named) {
            if chosen.iter().any(|(already, _)| *already == object) {
                continue;
            }
            if counts(&object) {
                if counted == context::MAX_TABLES {
                    continue;
                }
                counted += 1;
            }
            chosen.push((object, kind));
        }
        chosen
    }
}

/// The rows "+ table" lists for `filter`: the tables and views of
/// `offered` whose names hold it, in either case, the ones whose names
/// start with it first, no more than [`PICKED`]; each with whether it is
/// already among `tables`, the ones in context.
pub(crate) fn picker_rows<'a>(
    offered: &'a [(ObjectRef, ObjectKind)],
    tables: &[ObjectRef],
    filter: &str,
) -> Vec<(&'a ObjectRef, ObjectKind, bool)> {
    let filter = filter.trim().to_lowercase();
    let holding = |starts: bool| {
        let filter = &filter;
        offered.iter().filter(move |(object, _)| {
            let name = object.name.to_lowercase();
            name.starts_with(filter.as_str()) == starts && name.contains(filter.as_str())
        })
    };
    holding(true)
        .chain(holding(false))
        .take(PICKED)
        .map(|(object, kind)| (object, *kind, tables.contains(object)))
        .collect()
}

/// How many rows "+ table" lists at most.
pub(crate) const PICKED: usize = 12;

/// What the field's Context line says of a request for a line, before it
/// is sent: the tables whose columns would go, and how many names beside
/// them. Worked out as the request is (`send_ask`, `payload::schema`),
/// with what the person's and the administrator's settings hide by name
/// left out. What is hidden for what it reads (a view over a hidden
/// table), and what a session that guards anything keeps to itself (a
/// system schema's names, a relation it cannot read into), only the
/// session knows as it sends: the count is not exact while a setting
/// hides a table or masks a column.
#[derive(Debug, PartialEq, Eq)]
pub struct Context {
    /// The schema bare names are read in: a table of it is shown by its
    /// name alone.
    pub home: String,
    pub tables: Vec<ObjectRef>,
    /// Of `tables`, the ones the person added ("+ table").
    pub added: Vec<ObjectRef>,
    /// The names that go beside `tables`.
    pub names: usize,
    /// Whether no setting hides a table or masks a column: the count is
    /// the count.
    pub exact: bool,
    /// The tables and views "+ table" lists: every one known that no
    /// setting hides by its name.
    pub offered: Vec<(ObjectRef, ObjectKind)>,
    /// The connection's Ask switch, which sends the person's approved
    /// descriptions and published queries: `None` where the verified
    /// record could not be read, and the switch is not offered.
    pub notes: Option<bool>,
}

#[cfg(test)]
thread_local! {
    /// How many times this thread worked a `Context` out.
    pub(crate) static CONTEXTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Context {
    pub(crate) fn of(
        listed: &Listed,
        sources: &Sources,
        added: &[ObjectRef],
        line: &str,
        script: &str,
    ) -> Self {
        #[cfg(test)]
        CONTEXTS.with(|count| count.set(count.get() + 1));
        let shown = |object: &ObjectRef| !sources.hides_by_name(&object.schema, &object.name);
        // The request picks among every name and the session drops the
        // hidden ones: so does this.
        let chosen = listed.chosen(added, line, script, sources).into_iter();
        let tables: Vec<ObjectRef> = chosen
            .map(|(object, _)| object)
            .filter(|object| shown(object))
            .collect();
        let offered = listed.known.iter().filter(|(object, _)| shown(object));
        let names = listed
            .known
            .iter()
            .map(|(object, _)| object)
            .filter(|object| shown(object))
            .take(crate::assistant::payload::MAX_NAMES)
            .filter(|object| !tables.contains(object))
            .count();
        Self {
            home: listed.home.clone(),
            added: added
                .iter()
                .filter(|object| tables.contains(object))
                .cloned()
                .collect(),
            tables,
            names,
            // The session drops names whenever it guards anything, a
            // masked column alone too.
            exact: !sources.guards_anything(),
            offered: offered.cloned().collect(),
            notes: None,
        }
    }
}

/// What a `Context` was worked out from: it is worked out again when any
/// of these is another.
#[derive(PartialEq)]
pub(crate) struct ContextOf {
    line: String,
    added: Vec<ObjectRef>,
    script: crate::model::TextPrint,
    home: String,
    /// How many tables and views the tree lists, and a hash of their
    /// schemas, names and kinds.
    tree: (usize, u64),
    sources: Sources,
    notes: Option<bool>,
}

impl ContextOf {
    /// Of `line` over `script` on `workspace`, under `sources`. It reads
    /// the script and the tree's names once, and copies neither.
    fn new(
        workspace: &Workspace,
        sources: Sources,
        added: &[ObjectRef],
        line: &str,
        script: &str,
    ) -> Self {
        use std::hash::{Hash as _, Hasher as _};
        let mut count = 0;
        // Each schema's hash is added to the others': the map's order is
        // no part of it.
        let mut tree = 0u64;
        for (schema, node) in &workspace.tree.nodes {
            let mut hasher = std::hash::DefaultHasher::new();
            schema.hash(&mut hasher);
            for object in node.objects.value.iter().flatten() {
                object.name.hash(&mut hasher);
                std::mem::discriminant(&object.kind).hash(&mut hasher);
                count += 1;
            }
            tree = tree.wrapping_add(hasher.finish());
        }
        Self {
            line: line.to_owned(),
            added: added.to_vec(),
            script: crate::model::TextPrint::of(script),
            home: home_of(workspace),
            tree: (count, tree),
            sources,
            notes: None,
        }
    }
}

/// The last `Context` worked out for a field, and what from.
pub(crate) type ContextKept = std::sync::Arc<(ContextOf, Context)>;

/// Where an answer goes in `text`, which `statements` split, for a
/// request sent with the cursor at `at`: after the statement there, at
/// the end of its line (a comment after it stays with it), or right after
/// it where another starts on that line; and whether that statement has
/// no `;`. `None` where nothing but blank follows there: the answer goes
/// under the script.
fn landing(
    (statements, tokens): (&[tabletist_db::sql::Statement], &[tabletist_db::sql::Token]),
    text: &str,
    at: usize,
) -> Option<(usize, bool)> {
    let statement = tabletist_db::sql::statement_at(statements, at)?;
    let end = statement.end.min(text.len());
    let line_end = text[end..].find('\n').map_or(text.len(), |n| end + n);
    // Not inside a comment or a string that goes on past the line: right
    // after the statement then.
    let inside = |token: &tabletist_db::sql::Token| {
        token.kind != tabletist_db::sql::TokenKind::Whitespace
            && token.range.start < line_end
            && line_end < token.range.end
    };
    let line_end = match tokens.iter().any(inside) {
        true => end,
        false => line_end,
    };
    // Another statement whose SQL starts on that line: right after this
    // one. (A comment before a statement is part of it.)
    let line = text[..end].bytes().filter(|b| *b == b'\n').count() + 1;
    let shares = statements
        .iter()
        .any(|other| other.range.start >= end && other.first_line == line);
    let place = if shares { end } else { line_end };
    if text[place..].trim().is_empty() {
        return None;
    }
    Some((place, statement.end == statement.range.end))
}

/// What goes after the block `sql` so that the statement after it is a
/// statement of its own: nothing where its last code is a `;`; else a
/// `;`, on a line of its own where the block ends in a comment that runs
/// to the end of its line. A block that ends in a `;` and such a comment
/// gets a line break, so what follows it on its line is not the
/// comment's. Without `dialect`, a `;` unless it ends in one.
fn closing(dialect: Option<tabletist_db::Dialect>, sql: &str) -> &'static str {
    use tabletist_db::sql::TokenKind;
    let Some(dialect) = dialect else {
        return match sql.trim_end().ends_with(';') {
            true => "",
            false => ";",
        };
    };
    let tokens = tabletist_db::sql::tokenize(dialect, sql);
    let mut said = tokens
        .iter()
        .filter(|token| token.kind != TokenKind::Whitespace);
    let last = said.clone().next_back();
    let code = said.rfind(|token| token.kind != TokenKind::Comment);
    let ends = code.is_some_and(|token| token.kind == TokenKind::Semicolon);
    // `--` and `#` run to the end of the line, whatever they end with;
    // `/* */` closes.
    let runs_on = last.is_some_and(|token| {
        token.kind == TokenKind::Comment && !sql[token.range.clone()].starts_with("/*")
    });
    match (ends, runs_on) {
        (true, true) => "\n",
        (true, false) => "",
        (false, true) => "\n;",
        (false, false) => ";",
    }
}

/// The end of the statement `cursor` is in, in `text` (`statement_at`):
/// an edit before it moves it, wherever in the statement the cursor was.
/// The cursor itself where the script has no statement.
fn statement_end(dialect: Option<tabletist_db::Dialect>, text: &str, cursor: usize) -> usize {
    let statements = dialect
        .map(|dialect| tabletist_db::sql::statements(dialect, text))
        .unwrap_or_default();
    tabletist_db::sql::statement_at(&statements, cursor).map_or(cursor, |statement| statement.end)
}

/// The line (from 1) of `sql`'s script that its open Ask field's gap
/// opens under: the last line of the block a refining field refines,
/// else the line of the place its answer lands, as the script is now.
/// None with no field open.
pub(crate) fn field_line(dialect: Option<tabletist_db::Dialect>, sql: &SqlTab) -> Option<usize> {
    let ask = sql.ask.as_ref()?;
    let byte = match (ask.refines, sql.suggested()) {
        (true, Some(suggestion)) => suggestion.range.end,
        // Where the answer would go now (`asked`): after the statement it
        // was put after, else where the edits moved it, found as a
        // statement again; under the script where only blank follows.
        _ => {
            let statements = dialect
                .map(|dialect| tabletist_db::sql::statements(dialect, &sql.text))
                .unwrap_or_default();
            let tokens = dialect
                .map(|dialect| tabletist_db::sql::tokenize(dialect, &sql.text))
                .unwrap_or_default();
            // A refining field has a place only while its request is out
            // (`send_ask`); else it follows the cursor's statement.
            let waiting = matches!(ask.phase, AskPhase::Waiting { .. });
            let at = match ask.lands.as_ref() {
                Some(lands) if waiting || !ask.refines => {
                    landed_at(dialect, lands, &statements, &sql.text)
                }
                _ => statement_end(dialect, &sql.text, sql.cursor),
            };
            let split = (statements.as_slice(), tokens.as_slice());
            match landing(split, &sql.text, at) {
                Some((byte, _)) => byte,
                None => sql.text.trim_end().len(),
            }
        }
    };
    let byte = byte.min(sql.text.len());
    Some(
        sql.text.as_bytes()[..byte]
            .iter()
            .filter(|b| **b == b'\n')
            .count()
            + 1,
    )
}

/// Where the end of the statement `lands` was sent after is in `now`,
/// which `statements` split: the end of the statement in `now` that reads
/// as it did, the one nearest where the edits since moved it where it
/// reads so more than once. Where none reads so (it was edited), where
/// the edits moved its end (`Landing::in_script`).
fn landed_at(
    dialect: Option<tabletist_db::Dialect>,
    lands: &Landing,
    statements: &[tabletist_db::sql::Statement],
    now: &str,
) -> usize {
    let moved = lands.in_script(now);
    let Some(dialect) = dialect else {
        return moved;
    };
    let then = tabletist_db::sql::statements(dialect, &lands.then);
    let Some(sent) = then.iter().find(|statement| statement.end == lands.at) else {
        return moved;
    };
    statements
        .iter()
        .filter(|statement| statement.text == sent.text)
        .min_by_key(|statement| statement.end.abs_diff(moved))
        .map_or(moved, |statement| statement.end)
}

/// Where a block goes in a script: under it, after its last statement
/// (with whether that one has no `;`), or at a byte inside it, with what
/// goes before and after the block there.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Lands {
    Under {
        unterminated: bool,
    },
    /// At `byte`, with `gap` before the block and `close` after it.
    At {
        byte: usize,
        gap: String,
        close: &'static str,
    },
}

/// What starts a request's line in the script: a comment in every
/// dialect the assistant writes for (MySQL needs the space after `--`).
pub(crate) const ASKED: &str = "-- ✦ ";

/// The script's line for `request`: on one line, whatever it was typed on.
pub(crate) fn asked_line(request: &str) -> String {
    let flat: String = request
        .chars()
        .filter(|c| *c != '\r')
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    format!("{ASKED}{}", flat.trim())
}

/// The request a script's `line` holds, where it is a request's line.
pub(crate) fn asked_in(line: &str) -> Option<&str> {
    // As the editor marks it (`sql_text::asks`): the whole of `ASKED`.
    line.trim_start().strip_prefix(ASKED).map(str::trim)
}

/// The request on the line of `text` the `cursor` is on, with where the
/// line starts: where the line's first code, read in `dialect`, is a
/// request's comment (`ASKED`), and not a line inside a string or a
/// block comment.
fn asked_at(
    dialect: Option<tabletist_db::Dialect>,
    text: &str,
    cursor: usize,
) -> Option<(usize, String)> {
    use tabletist_db::sql::TokenKind;
    // Text set from elsewhere may leave the cursor inside a character.
    let cursor = text.floor_char_boundary(cursor.min(text.len()));
    let start = text[..cursor].rfind('\n').map_or(0, |n| n + 1);
    let end = text[start..].find('\n').map_or(text.len(), |n| start + n);
    let tokens = tabletist_db::sql::tokenize(dialect?, text);
    let first = tokens
        .iter()
        .filter(|token| token.range.end > start)
        .find(|token| token.kind != TokenKind::Whitespace)?;
    // One that starts before the line (a string, a block comment) holds it.
    if first.range.start < start || first.range.start >= end || first.kind != TokenKind::Comment {
        return None;
    }
    let said = &text[first.range.clone()];
    said.starts_with(ASKED)
        .then(|| asked_in(said))
        .flatten()
        .map(|line| (start, line.to_owned()))
}

/// Puts the assistant's statement into `sql`'s script as a block of its
/// own, where `lands` says. Over the block go the requests that brought
/// it (`ASKED` lines): a refine's `earlier` ones, then its own, unless it
/// is the last one again. Under the script: after an empty line, or
/// alone in an empty script; after a last statement with no `;` one goes
/// on a line of its own first, so the block is a statement of its own to
/// Run and Run all. Inside it: between what `lands` puts before and
/// after it.
/// Discarding the block takes what it put in out with it. A block still
/// suggested is the script's from here on. Under an editor that is
/// `shown` the keyboard is not asked for: the editor takes it as it draws
/// the block, where it is free to take
/// (`sql_text::block_takes_keyboard`), and leaves it where the person is
/// typing somewhere else. One behind another tab takes it when its tab
/// comes to the front.
fn put_block(
    sql: &mut SqlTab,
    answered: AskAnswered,
    shown: bool,
    (lands, earlier): (Lands, Vec<String>),
) {
    let AskAnswered { answer, sent, took } = answered;
    let (asked, tables) = sql
        .ask
        .take()
        .map(|ask| (ask.line, ask.added))
        .unwrap_or_default();
    let mut thread = earlier;
    let own = asked_line(&asked);
    if thread.last() != Some(&own) {
        thread.push(own);
    }
    let thread: String = thread.iter().map(|line| format!("{line}\n")).collect();
    // As the assistant wrote it, but the blank it ends with: the block
    // ends on its last line, where its card's gap opens.
    let written = answer.sql.trim_end();
    let before = sql.text.clone();
    let (from, start, end, added) = match lands {
        Lands::Under { unterminated } => {
            let from = sql.text.len();
            let gap = match (&sql.text, unterminated) {
                (text, _) if text.is_empty() => "",
                (text, true) if text.ends_with('\n') => ";\n\n",
                (_, true) => "\n;\n\n",
                (text, false) if text.ends_with('\n') => "\n",
                (_, false) => "\n\n",
            };
            sql.text.push_str(gap);
            sql.text.push_str(&thread);
            let start = sql.text.len();
            sql.text.push_str(written);
            let end = sql.text.len();
            (from, start, end, end)
        }
        Lands::At { byte, gap, close } => {
            // A line break where one follows already would be a second.
            let rest = &sql.text[byte..];
            let close = match close == "\n" && (rest.is_empty() || rest.starts_with(['\n', '\r'])) {
                true => "",
                false => close,
            };
            let block = format!("{gap}{thread}{written}{close}");
            sql.text.insert_str(byte, &block);
            // A line break after it is what was added, not the block: the
            // block ends on its own last line.
            let end = match close {
                "\n" => byte + block.len() - 1,
                _ => byte + block.len(),
            };
            (
                byte,
                byte + gap.len() + thread.len(),
                end,
                byte + block.len(),
            )
        }
    };
    sql.suggestion = Some(Suggestion {
        range: start..end,
        added: from..added,
        with: sql.text.clone(),
        asked,
        tables,
        says: answer.says,
        assumed: answer.assumed,
        changes_data: answer.changes_data,
        sent,
        used: answer.used,
        took,
    });
    // Of two changes the editor has not seen, the script before the first.
    sql.pending_block.get_or_insert(before);
    sql.ask = None;
    sql.cursor = start;
    sql.go_to = Some(start);
    if !shown {
        sql.focus_editor = true;
    }
    sql.completion = None;
    sql.completion_wanted = None;
}

/// Whether `result`, a statement that answers a field that refines the
/// block `sql` suggests, takes the block's place: not where the script was
/// typed in since, which made the block the person's.
fn answer_replaces_block(sql: &SqlTab, result: &Result<AskAnswered, AskFailure>) -> bool {
    let refines = sql.ask.as_ref().is_some_and(|ask| ask.refines);
    let statement = matches!(result, Ok(answered) if !answered.answer.sql.trim().is_empty());
    refines && statement && sql.suggested().is_some()
}

/// Takes the suggested block out of `sql`'s script with what was put in
/// with it, as Discard does, for the answer that refines it to go where
/// it was: returns that byte, what went before the block there but the
/// requests' lines, and those lines, which go back over the answer. The
/// script the editor last saw is kept for its undo.
fn take_block_out(sql: &mut SqlTab) -> Option<(usize, String, Vec<String>)> {
    let suggestion = sql.suggestion.take()?;
    let gap = sql
        .text
        .get(suggestion.added.start..suggestion.range.start)?;
    let mut earlier = Vec::new();
    let mut rest = String::new();
    for line in gap.split_inclusive('\n') {
        match asked_in(line) {
            Some(_) => earlier.push(line.trim().to_owned()),
            None => rest.push_str(line),
        }
    }
    let gap = rest;
    sql.text.get(suggestion.added.clone())?;
    let before = sql.text.clone();
    let at = suggestion.added.start;
    sql.text.replace_range(suggestion.added, "");
    sql.pending_block.get_or_insert(before);
    Some((at, gap, earlier))
}

impl App {
    /// The Ask field's actions, and the suggested block's.
    pub(super) fn ask_action(&mut self, action: Action) {
        match action {
            Action::AskAi { tab, sql_tab } => self.open_ask(tab, sql_tab, true),
            Action::SendAsk { tab, sql_tab } => self.send_ask(tab, sql_tab),
            Action::CloseAsk { tab, sql_tab } => self.close_ask(tab, sql_tab),
            Action::AcceptAi { tab, sql_tab, run } => self.accept_ai(tab, sql_tab, run),
            Action::DiscardAi { tab, sql_tab } => self.discard_ai(tab, sql_tab),
            Action::SuggestionTypedOver { tab, sql_tab } => {
                if let Some(sql) = self.sql_tab_mut(tab, sql_tab)
                    && sql.suggested().is_none()
                {
                    sql.suggestion = None;
                }
            }
            Action::ShowWhatIsSent { tab, sql_tab } => self.show_what_is_sent(tab, sql_tab),
            Action::SetAskNotes { tab, on } => self.set_ask_notes(tab, on),
            Action::CloseWhatIsSent { tab, sql_tab } => self.close_what_is_sent(tab, sql_tab),
            Action::CopyAskPayload { tab, sql_tab } => self.copy_ask_payload(tab, sql_tab),
            Action::MoveChoice { tab, sql_tab, back } => self.move_choice(tab, sql_tab, back),
            Action::Choose { tab, sql_tab, at } => self.choose_reading(tab, sql_tab, at),
            Action::DropQuestion { tab, sql_tab } => self.drop_question(tab, sql_tab),
            Action::ForgetReadings { tab, phrase } => {
                if let Some(conn) = self.workspace(tab).map(|w| w.conn_id.clone()) {
                    self.forget_readings(&conn.0, phrase.as_deref());
                    // Its body had the readings forgotten.
                    self.show_again_what_is_sent(&conn, None);
                }
            }
            Action::PickAskTable { tab, sql_tab, open } => {
                // Not while a request is out: what it sends is settled.
                if let Some(ask) = self
                    .sql_tab_mut(tab, sql_tab)
                    .and_then(|sql| sql.ask.as_mut())
                    .filter(|ask| !(open && matches!(ask.phase, AskPhase::Waiting { .. })))
                {
                    ask.picking = open.then(|| crate::model::Picking {
                        focus: true,
                        ..Default::default()
                    });
                    ask.focus = !open;
                }
            }
            Action::AddAskTable {
                tab,
                sql_tab,
                table,
            } => self.change_added(tab, sql_tab, |added| {
                if !added.contains(&table) {
                    added.push(table);
                }
            }),
            Action::RemoveAskTable {
                tab,
                sql_tab,
                table,
            } => self.change_added(tab, sql_tab, |added| added.retain(|kept| *kept != table)),
            // Over a block, opening the field refines it.
            Action::RefineAi { tab, sql_tab } => self.open_ask(tab, sql_tab, false),
            _ => {}
        }
    }

    /// Changes the tables the open field of the SQL editor `id` added, and
    /// closes its list: the keyboard goes back to the field. "What is
    /// sent?", where it shows, is worked out again for them. Nothing
    /// while the request is out: it went without the change.
    fn change_added(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        change: impl FnOnce(&mut Vec<ObjectRef>),
    ) {
        let Some(ask) = self.sql_tab_mut(tab, id).and_then(|sql| sql.ask.as_mut()) else {
            return;
        };
        // The list closes either way, and the keyboard goes back to the
        // field, where Esc cancels a request that is out.
        let listed = ask.picking.take().is_some();
        ask.focus |= listed;
        if matches!(ask.phase, AskPhase::Waiting { .. }) {
            return;
        }
        change(&mut ask.added);
        ask.focus = true;
        if ask.sent.is_some() {
            self.show_what_is_sent(tab, id);
        }
    }

    /// Opens the field, or gives the keyboard to one that is open. Not
    /// where the assistant is off, nor on a connection without SQL
    /// (Redis). Opened while a block is suggested, it refines the block:
    /// it starts with the request that brought it, and its answer takes
    /// the block's place. Ask's key (`on_line`) on a request's line
    /// (`asked_at`) starts it with that request instead, a new ask, unless
    /// the line is the suggested block's own. The key is looked for where nothing has looked
    /// yet, and an open field that waits for a line, or says no key is
    /// set up, says what is known of the key now: one may have been set
    /// up in Settings since.
    fn open_ask(&mut self, tab: ConnTabId, id: TabId, on_line: bool) {
        let offered = |workspace| offered(&self.settings, workspace);
        if !self.workspace(tab).is_some_and(offered) {
            return;
        }
        self.know_of_ai_key();
        let dialect = self
            .workspace(tab)
            .and_then(|workspace| workspace.driver.program_dialect());
        let phase = match self.assistant.lacks_key() {
            true => AskPhase::NotSetUp,
            false => AskPhase::Typing,
        };
        let Some(sql) = self.sql_tab_mut(tab, id) else {
            return;
        };
        sql.completion = None;
        sql.completion_wanted = None;
        match &mut sql.ask {
            Some(ask) => {
                ask.focus = true;
                if matches!(ask.phase, AskPhase::Typing | AskPhase::NotSetUp) {
                    ask.phase = phase;
                }
            }
            None => {
                // Ask's key on a request's line that is not the suggested
                // block's own: that request again, as a new ask.
                let asked = match on_line {
                    true => asked_at(dialect, &sql.text, sql.cursor),
                    false => None,
                };
                let own = |at: usize| {
                    sql.suggested()
                        .is_some_and(|suggestion| suggestion.added.contains(&at))
                };
                let again = asked.filter(|(at, _)| !own(*at)).map(|(_, line)| line);
                // A refine starts from the request that brought the block,
                // with the tables it added.
                let refined = match again {
                    Some(_) => None,
                    None => sql
                        .suggested()
                        .map(|suggestion| (suggestion.asked.clone(), suggestion.tables.clone())),
                };
                let refines = refined.is_some();
                let (line, added) = refined.unwrap_or_default();
                let line = again.unwrap_or(line);
                let mut ask = Ask::new(line, phase);
                ask.added = added;
                ask.refines = refines;
                // Its answer lands under the statement the cursor is in
                // now, wherever the cursor is when it is sent.
                if !refines {
                    ask.lands = Some(Landing {
                        at: statement_end(dialect, &sql.text, sql.cursor),
                        then: sql.text.clone(),
                    });
                }
                sql.ask = Some(ask);
            }
        }
    }

    /// Sends the field's line: with the tables it and the script name,
    /// for the session to describe, the names the tree has listed, and
    /// what agents are kept from on this connection. Nothing of an empty
    /// line, of one being answered, or where no key is set up. Where
    /// what agents are kept from cannot be known, nothing is sent and the
    /// field says so. A session closed while idle is connected again for
    /// it, and one that takes no commands is sent nothing: the field
    /// stays as it is, and Enter can be pressed again.
    fn send_ask(&mut self, tab: ConnTabId, id: TabId) {
        let Some(workspace) = self.workspace(tab) else {
            return;
        };
        let ask = workspace.sql_tab(id).and_then(|sql| sql.ask.as_ref());
        let sends = ask.is_some_and(|ask| match ask.phase {
            AskPhase::Waiting { .. } | AskPhase::NotSetUp => false,
            AskPhase::Typing
            | AskPhase::Said(_)
            | AskPhase::Failed(_)
            | AskPhase::Choosing { .. } => !ask.line.trim().is_empty(),
        });
        if !sends {
            return;
        }
        let (session, job, allowed) = match self.ask_job(tab, id) {
            Ok(prepared) => prepared,
            Err(Some(refused)) => {
                // No body stays shown beside the refusal.
                self.close_what_is_sent(tab, id);
                if let Some(ask) = self.sql_tab_mut(tab, id).and_then(|sql| sql.ask.as_mut()) {
                    ask.phase = AskPhase::Failed(refused);
                }
                return;
            }
            Err(None) => return,
        };
        // What it would send no longer shows once it is sent.
        self.close_what_is_sent(tab, id);
        if let Some(ask) = self.sql_tab_mut(tab, id).and_then(|sql| sql.ask.as_mut()) {
            ask.allowed = Some(Box::new(allowed));
        }
        let request = RequestId(self.next_id());
        self.backend.send(Command::Ask {
            session,
            request,
            ask: Box::new(job),
        });
        let dialect = self
            .workspace(tab)
            .and_then(|workspace| workspace.driver.program_dialect());
        if let Some(sql) = self.sql_tab_mut(tab, id) {
            // Where the field opened. A field that refines a block has no
            // place of its own: it takes the cursor's statement's, afresh
            // each time it sends, for an answer that cannot take the
            // block's place (the block was typed in since).
            let lands = Landing {
                at: statement_end(dialect, &sql.text, sql.cursor),
                then: sql.text.clone(),
            };
            if let Some(ask) = sql.ask.as_mut() {
                ask.phase = AskPhase::Waiting {
                    request,
                    since: Instant::now(),
                };
                match ask.refines {
                    true => ask.lands = Some(lands),
                    false => _ = ask.lands.get_or_insert(lands),
                }
            }
        }
    }

    /// The request the open field of the SQL editor `id` would send for
    /// its line as it stands, and the session it goes on: with the tables
    /// the line and the script name, for the session to describe, the
    /// names the tree has listed, and what agents are kept from on this
    /// connection. A session closed while idle is connected again for it.
    /// `Err(None)` where nothing goes: no field is open, the connection
    /// has no SQL, or its session takes no commands yet (a connect again
    /// that asks for a secret first). `Err(Some(_))` where it is refused
    /// because what agents are kept from cannot be known: fail closed,
    /// without a session woken. With the job, what it was worked out
    /// under: the job is made of it, so the two never differ.
    fn ask_job(
        &mut self,
        tab: ConnTabId,
        id: TabId,
    ) -> Result<(SessionId, AskJob, Allowed), Option<AskFailure>> {
        let workspace = self.workspace(tab).ok_or(None)?;
        // Nothing of it without SQL (Redis).
        if workspace.driver.program_dialect().is_none() {
            return Err(None);
        }
        let open = workspace.sql_tab(id).is_some_and(|sql| sql.ask.is_some());
        if !open {
            return Err(None);
        }
        // Fail closed: the backend refuses a policy that was not read as
        // well, and here the person is told without a session woken.
        match self.ask_sources(workspace) {
            Some(sources) if !sources.policy_unread => {}
            _ => {
                let refused = Refusal::PolicyNeedsFixing.to_string();
                return Err(Some(AskFailure::Refused(refused)));
            }
        }
        self.wake(tab);
        // The session is read after the wake, which replaces it.
        let workspace = self.workspace(tab).ok_or(None)?;
        if !workspace.takes_commands() {
            return Err(None);
        }
        let sql = workspace.sql_tab(id).ok_or(None)?;
        let ask = sql.ask.as_ref().ok_or(None)?;
        // What may go now, from the session woken: the job is made of it.
        let allowed = self.ask_allowed(workspace, sql).ok_or(None)?;
        let sources = allowed.sources.clone();
        let line = &ask.line;
        let named = workspace.server_version.value.as_deref();
        let engine = engine_name(Engine::of(workspace.driver, named));
        let listed = Listed::of(workspace);
        // A saved query's editor holds its SQL: none of it goes, nor do
        // the tables it names.
        let script = script_of(sql);
        let tables = listed.chosen(&ask.added, line, script, &sources);
        let (home, listed) = (listed.home.clone(), listed.names());
        let job = AskJob {
            base: allowed.provider.base.clone(),
            from: allowed.provider.from.clone(),
            model: allowed.provider.model.clone(),
            engine: engine.to_owned(),
            version: named.and_then(|named| version_of(named, engine)),
            home,
            listed,
            tables,
            sources,
            script: script.to_owned(),
            text: line.clone(),
            readings: self.readings_of(&workspace.conn_id.0).to_vec(),
            log: Some(self.dirs.agents_log_file()),
            log_days: self.managed.log_days(self.settings.mcp_log_days),
            connection: (workspace.conn_id.0.clone(), workspace.name.clone()),
            knowledge: allowed.knowledge.clone(),
            // It goes only once the window finds it still what may go.
            confirm: true,
        };
        Ok((workspace.session, job, allowed))
    }

    /// "What is sent?" for the open field's line as it stands: the
    /// session works out what the request would send, exactly as it
    /// would for the request, and sends nothing. An empty line too: the
    /// script and the schema still go. No key is needed for it. Refused,
    /// as the request is, where what agents are kept from cannot be
    /// known. One asked for before is dropped. Nothing while the request
    /// is out.
    fn show_what_is_sent(&mut self, tab: ConnTabId, id: TabId) {
        // Not while the request is out: a Preview queued behind it would
        // be one nobody cancels.
        let waiting = self
            .workspace(tab)
            .and_then(|workspace| workspace.sql_tab(id))
            .and_then(|sql| sql.ask.as_ref())
            .is_some_and(|ask| matches!(ask.phase, AskPhase::Waiting { .. }));
        if waiting {
            return;
        }
        let (session, job, allowed) = match self.ask_job(tab, id) {
            Ok(prepared) => prepared,
            Err(Some(refused)) => {
                self.close_what_is_sent(tab, id);
                if let Some(ask) = self.sql_tab_mut(tab, id).and_then(|sql| sql.ask.as_mut()) {
                    ask.sent = Some(WhatIsSent::Failed(refused));
                }
                return;
            }
            // Where nothing can be worked out now (the connection is
            // down), an older body is not left showing.
            Err(None) => {
                self.close_what_is_sent(tab, id);
                return;
            }
        };
        self.close_what_is_sent(tab, id);
        let to = SentTo {
            model: job.model.clone(),
            home: job.home.clone(),
            script: (!job.script.is_empty()).then(|| job.script.lines().count()),
            saved_query: allowed.linked.is_some(),
            allowed,
        };
        let request = RequestId(self.next_id());
        self.backend.send(Command::Preview {
            session,
            request,
            ask: Box::new(job),
        });
        if let Some(ask) = self.sql_tab_mut(tab, id).and_then(|sql| sql.ask.as_mut()) {
            ask.sent = Some(WhatIsSent::Reading { request, to });
        }
    }

    /// Works out again "What is sent?" wherever it shows on the connection
    /// `conn`, but in the editor `except`: the readings it sends changed.
    fn show_again_what_is_sent(
        &mut self,
        conn: &crate::connections::ConnectionId,
        except: Option<(ConnTabId, TabId)>,
    ) {
        let shown: Vec<(ConnTabId, TabId)> = self
            .open_connections()
            .filter(|(_, workspace)| workspace.conn_id == *conn)
            .flat_map(|(tab, workspace)| {
                workspace.tabs.iter().filter_map(move |open| match open {
                    crate::model::Tab::Sql(sql)
                        if sql.ask.as_ref().is_some_and(|ask| ask.sent.is_some()) =>
                    {
                        Some((tab, sql.id))
                    }
                    _ => None,
                })
            })
            .filter(|shown| Some(*shown) != except)
            .collect();
        for (tab, id) in shown {
            // As in `refresh_what_is_sent`: not by itself.
            if self
                .workspace(tab)
                .is_some_and(Workspace::sleeps_behind_onepassword)
            {
                self.close_what_is_sent(tab, id);
            } else {
                self.show_what_is_sent(tab, id);
            }
        }
    }

    /// Closes "What is sent?"; one the session still works out is
    /// cancelled.
    fn close_what_is_sent(&mut self, tab: ConnTabId, id: TabId) {
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        let session = workspace.session;
        let Some(ask) = workspace.sql_tab_mut(id).and_then(|sql| sql.ask.as_mut()) else {
            return;
        };
        if let Some(WhatIsSent::Reading { request, .. }) = ask.sent.take() {
            self.backend.send(Command::Cancel { session, request });
        }
    }

    /// Copies the request body "What is sent?" shows, and says so. The
    /// key is a header, never part of it.
    fn copy_ask_payload(&mut self, tab: ConnTabId, id: TabId) {
        let sql = self
            .workspace(tab)
            .and_then(|workspace| workspace.sql_tab(id));
        let ask = sql.and_then(|sql| sql.ask.as_ref());
        let Some(WhatIsSent::Shown { previewed, .. }) = ask.and_then(|ask| ask.sent.as_ref())
        else {
            return;
        };
        self.to_clipboard = Some(previewed.payload.clone());
        let words = gettext(self.locale, "Copied the request");
        self.said = Some(self.look.label(&words));
    }

    /// "What is sent?" came back. Its field is the one that reads
    /// `request`, whichever tab it is on; nobody's where the field closed,
    /// its line changed or it was asked for again since.
    pub(super) fn previewed(&mut self, request: RequestId, result: Result<Previewed, AskFailure>) {
        let reads = |ask: &&mut Ask| matches!(ask.sent, Some(WhatIsSent::Reading { request: read, .. }) if read == request);
        let found = self.tabs.iter_mut().find_map(|tab| {
            let crate::model::ConnTabContent::Workspace(workspace) = &mut tab.content else {
                return None;
            };
            workspace
                .sql_tabs_mut()
                .find_map(|sql| sql.ask.as_mut().filter(reads))
        });
        // A cancelled one closes quietly, as a cancelled request does.
        if let Some(ask) = found {
            let to = match ask.sent.take() {
                Some(WhatIsSent::Reading { to, .. }) => to,
                _ => return,
            };
            ask.sent = match result {
                Ok(previewed) => Some(WhatIsSent::Shown { previewed, to }),
                Err(AskFailure::Cancelled) => None,
                Err(failure) => Some(WhatIsSent::Failed(failure)),
            };
        }
    }

    /// What `workspace`'s session reaches now: its connection's target,
    /// with the database, the way in and the attachments the session
    /// opened with, which a switch of database or an edit of the saved
    /// connection since leaves apart from the saved one's. `None` where
    /// the connection is no longer saved or programs get none of it.
    pub(crate) fn workspace_target(
        &self,
        workspace: &Workspace,
    ) -> Option<crate::connections::target::Target> {
        let saved = self.connections.get(&workspace.conn_id)?;
        saved.spec.driver.agent_support()?;
        let mut live = saved.clone();
        live.spec = workspace.spec.clone();
        live.password = workspace.password_mode;
        live.ssh_secret = workspace.ssh_mode;
        live.password_command = workspace.password_command.clone();
        live.onepassword = workspace.onepassword.clone();
        // Each attachment as the session attached it.
        let mut all = self.connections.connections.clone();
        for to in &workspace.attached {
            let named = workspace
                .spec
                .attach
                .iter()
                .find(|each| each.name == to.name)
                .map(|each| each.connection.clone());
            match &to.saved {
                Some(attached) => {
                    if let Some(other) = all.iter_mut().find(|other| other.id == attached.id) {
                        other.spec = attached.spec.clone();
                        other.password = attached.password;
                        other.ssh_secret = attached.ssh_secret;
                        other.password_command = attached.password_command.clone();
                        other.onepassword = attached.onepassword.clone();
                    }
                }
                None => all.retain(|other| Some(&other.id.0) != named.as_ref()),
            }
        }
        crate::connections::target::target(&live, &all).ok()
    }

    /// The target Ask's switch is about on `workspace`: its connection's,
    /// as the saved connection reaches it now, where the window reaches
    /// that one. `None` where it reaches another (another database of the
    /// server, a host edited since it connected) or none: there nothing
    /// of the person's notes goes, whatever the switch says elsewhere.
    fn ask_target(&self, workspace: &Workspace) -> Option<crate::connections::target::Target> {
        let saved = self.connections.get(&workspace.conn_id)?;
        let now = self.approval_now(saved).target?;
        // An attachment no saved connection backs may still be live in the
        // session: nothing is approved or sent for it.
        (now.resolved() && self.workspace_target(workspace)? == now).then_some(now)
    }

    /// `workspace`'s Ask switch, which sends the person's approved
    /// descriptions and published queries with a request: an approval of
    /// its own, apart from the assistant's switch, for the target it was
    /// turned on for. `None` where it cannot be turned here: the verified
    /// record could not be read, or the window reaches another target
    /// than its saved connection's.
    pub(crate) fn ask_switch(&self, workspace: &Workspace) -> Option<bool> {
        if !self.approvals.loaded {
            return None;
        }
        let target = self.ask_target(workspace)?;
        let on = self.approvals.record.ask.get(&workspace.conn_id.0);
        Some(on == Some(&target))
    }

    /// Turns the Ask switch of `tab`'s connection on, for the target it
    /// reaches, or off: an approval. Off is in force at once; on once it
    /// is written. "What is sent?", where it shows, is worked out again as
    /// it takes.
    fn set_ask_notes(&mut self, tab: ConnTabId, on: bool) {
        let Some(workspace) = self.workspace(tab) else {
            return;
        };
        // Nothing to switch where it cannot be turned here.
        if self.ask_switch(workspace).is_none_or(|now| now == on) {
            return;
        }
        let Some(target) = self.ask_target(workspace) else {
            return;
        };
        let edit = Edit::Ask {
            connection: workspace.conn_id.0.clone(),
            target: on.then(|| Box::new(target)),
        };
        self.approve(vec![edit], Vec::new());
    }

    /// What the verified record lets Ask send of the person's words on
    /// `workspace`: the descriptions shared with Ask, as the file has them
    /// now on the target the window reaches, and the publications in
    /// force there, by their names, words and parameters. `None` where
    /// its Ask switch is off for that target, or the window reaches
    /// another. The catalog is checked as the request is prepared.
    pub(crate) fn ask_knowledge(&self, workspace: &Workspace) -> Option<Knowledge> {
        if self.ask_switch(workspace) != Some(true) {
            return None;
        }
        let target = self.ask_target(workspace)?;
        let id = &workspace.conn_id;
        let notes = crate::descriptions::notes_shared(
            &self.approvals.record,
            self.descriptions(),
            &id.0,
            Some(&target),
            Audience::Ask,
        );
        // In force on the target as the saved connection reaches it, the
        // one the window reaches: published and not withdrawn since, for
        // its dialect, its guards and its attachments, whatever programs
        // may do of the connection.
        let published = self
            .effective(id)
            .map(|effective| self.operations_on(&effective.agentable))
            .unwrap_or_default()
            .iter()
            .map(|operation| Published::of(&operation.approved))
            .collect();
        Some(Knowledge { notes, published })
    }

    /// Where a request goes now: the provider's address, the model and
    /// where the key is read.
    fn ask_provider(&self) -> Provider {
        Provider {
            base: self.assistant_url.clone(),
            model: self
                .settings
                .ai_model
                .clone()
                .unwrap_or_else(|| crate::assistant::DEFAULT_MODEL.to_owned()),
            from: self.key_from(),
        }
    }

    /// What a request from the editor `sql` on `workspace` would be
    /// worked out under now: the assistant on, what agents are kept from
    /// read, the person's words the record lets go, where it goes, the
    /// session and what it reaches, and the saved query the editor holds.
    /// `None` where nothing may go.
    pub(crate) fn ask_allowed(&self, workspace: &Workspace, sql: &SqlTab) -> Option<Allowed> {
        if !offered(&self.settings, workspace) {
            return None;
        }
        let sources = self
            .ask_sources(workspace)
            .filter(|sources| !sources.policy_unread)?;
        Some(Allowed {
            sources,
            knowledge: self.ask_knowledge(workspace),
            provider: self.ask_provider(),
            session: workspace.session,
            target: self.workspace_target(workspace),
            linked: sql.query.as_ref().map(|link| link.base.id.clone()),
        })
    }

    /// The backend asks whether `request` may go now: it may where a
    /// field still waits for it, and what the request was worked out
    /// under is what may go now: the settings, the provider, the verified
    /// record, the descriptions, the window's session and what it
    /// reaches, and the editor's saved query. Anything else is a no, and
    /// nothing goes.
    pub(super) fn confirm_ask(&mut self, request: RequestId) {
        let waits = |ask: &Ask| matches!(ask.phase, AskPhase::Waiting { request: waited, .. } if waited == request);
        let found = self.open_connections().find_map(|(_, workspace)| {
            workspace.tabs.iter().find_map(|open| match open {
                crate::model::Tab::Sql(sql) => sql
                    .ask
                    .as_ref()
                    .filter(|ask| waits(ask))
                    .map(|ask| (workspace, sql, ask.allowed.clone())),
                _ => None,
            })
        });
        let go = match found {
            Some((workspace, sql, Some(allowed))) => {
                self.ask_allowed(workspace, sql).as_ref() == Some(&*allowed)
            }
            Some((_, _, None)) | None => false,
        };
        self.backend
            .send(Command::Assistant(AssistantCommand::Send { request, go }));
    }

    /// "What is sent?" shows what a request would send: where what it was
    /// worked out under changed (the assistant, the provider, the Ask
    /// switch, a description, a publication, the target, what is hidden,
    /// the session, the editor's saved query), it is worked out again, so
    /// that it never shows what would not go; where nothing may go, it
    /// closes. Each frame, for the ones that show.
    pub(crate) fn refresh_what_is_sent(&mut self) {
        let shown: Vec<(ConnTabId, TabId, Box<Allowed>)> = self
            .open_connections()
            .flat_map(|(tab, workspace)| {
                workspace.tabs.iter().filter_map(move |open| match open {
                    crate::model::Tab::Sql(sql) => {
                        let ask = sql.ask.as_ref()?;
                        if matches!(ask.phase, AskPhase::Waiting { .. }) {
                            return None;
                        }
                        match &ask.sent {
                            Some(WhatIsSent::Reading { to, .. } | WhatIsSent::Shown { to, .. }) => {
                                Some((tab, sql.id, Box::new(to.allowed.clone())))
                            }
                            Some(WhatIsSent::Failed(_)) | None => None,
                        }
                    }
                    _ => None,
                })
            })
            .collect();
        for (tab, id, was) in shown {
            let Some(workspace) = self.workspace(tab) else {
                continue;
            };
            let Some(sql) = workspace.sql_tab(id) else {
                continue;
            };
            // Working it out again would open the session, and nobody
            // asked for that: it closes, to be asked for again.
            if workspace.sleeps_behind_onepassword() {
                self.close_what_is_sent(tab, id);
                continue;
            }
            match self.ask_allowed(workspace, sql) {
                // Nothing may go now (the assistant turned off, the
                // rules unread): nothing shows as if it would.
                None => self.close_what_is_sent(tab, id),
                Some(now) if now != *was => self.show_what_is_sent(tab, id),
                Some(_) => {}
            }
        }
    }

    /// What agents are kept from on `workspace`'s connection, which the
    /// assistant is kept from too: the person's settings, as agents have
    /// them now, and each rule of the administrator's that matches. A
    /// policy that could not be read has no rule to give, and is marked
    /// so. None where the connection is no longer saved: what the person
    /// hid and masked on it went with it.
    pub(crate) fn ask_sources(&self, workspace: &Workspace) -> Option<Sources> {
        let saved = self.connections.get(&workspace.conn_id)?;
        Some(Sources {
            person: Source {
                tables: self.agents_tables(saved),
                masked: self.agents_masked(saved),
            },
            administrator: self
                .managed
                .sources(&workspace.spec, self.dirs.home.as_deref()),
            policy_unread: matches!(self.managed, Managed::Unreadable { .. }),
        })
    }

    /// What the Context line of the open field of the SQL editor `id`
    /// says: `kept` where that was worked out for the line, the script,
    /// the tree and the settings as they stand, else worked out now. A
    /// field that waits for its answer keeps what it showed as it was
    /// sent, whatever changed since. None where the line shows no table
    /// and no count: no field is open, no provider is set up, or what
    /// agents are kept from cannot be known (the connection is no longer
    /// saved, the administrator's rules could not be read), as `send_ask`
    /// refuses then.
    pub(crate) fn ask_context(
        &self,
        tab: ConnTabId,
        id: TabId,
        kept: Option<ContextKept>,
    ) -> Option<ContextKept> {
        let workspace = self.workspace(tab)?;
        let sql = workspace.sql_tab(id)?;
        let ask = sql.ask.as_ref()?;
        match ask.phase {
            AskPhase::NotSetUp => return None,
            AskPhase::Waiting { .. } if kept.is_some() => return kept,
            _ => {}
        }
        let sources = self.ask_sources(workspace)?;
        if sources.policy_unread {
            return None;
        }
        let script = script_of(sql);
        let mut of = ContextOf::new(workspace, sources, &ask.added, &ask.line, script);
        of.notes = self.ask_switch(workspace);
        if let Some(kept) = kept.filter(|kept| kept.0 == of) {
            return Some(kept);
        }
        let listed = Listed::of(workspace);
        let mut context = Context::of(&listed, &of.sources, &ask.added, &ask.line, script);
        context.notes = of.notes;
        Some(std::sync::Arc::new((of, context)))
    }

    /// An Ask ended. Its field is the one that waits for `request`,
    /// whichever tab it is on: a request's id is never another's, and the
    /// session it was sent on may have been replaced since (a tab closed
    /// while idle connects again as a new one). Nobody's where its tab is
    /// gone, or where the field closed or asked again since. The id of
    /// the connection whose field it found.
    pub(super) fn asked(
        &mut self,
        request: RequestId,
        result: Result<AskAnswered, AskFailure>,
    ) -> Option<String> {
        let waits = |sql: &&mut SqlTab| {
            matches!(
                &sql.ask,
                Some(Ask { phase: AskPhase::Waiting { request: waited, .. }, .. })
                    if *waited == request
            )
        };
        // With whether its editor is the one on screen: the tab in front
        // of the window's tab in front.
        let front = self.active_tab_id();
        let found = self.tabs.iter_mut().find_map(|tab| {
            let crate::model::ConnTabContent::Workspace(workspace) = &mut tab.content else {
                return None;
            };
            let active = workspace.active_tab;
            let dialect = workspace.driver.program_dialect();
            let conn = workspace.conn_id.0.clone();
            let sql = workspace.sql_tabs_mut().find(waits)?;
            let shown = tab.id == front && active == Some(sql.id);
            // A refine's answer goes where its block was; any other after
            // the statement the cursor was in as it was sent, wherever
            // the script's edits since have moved it.
            let replaced = match answer_replaces_block(sql, &result) {
                true => take_block_out(sql),
                false => None,
            };
            let statements = dialect
                .map(|dialect| tabletist_db::sql::statements(dialect, &sql.text))
                .unwrap_or_default();
            let tokens = dialect
                .map(|dialect| tabletist_db::sql::tokenize(dialect, &sql.text))
                .unwrap_or_default();
            let open = |last: &tabletist_db::sql::Statement| last.end == last.range.end;
            let under = Lands::Under {
                unterminated: statements.last().is_some_and(open),
            };
            let close = match &result {
                Ok(answered) => closing(dialect, &answered.answer.sql),
                Err(_) => "",
            };
            // A refine's earlier requests go back over its answer.
            let earlier = replaced
                .as_ref()
                .map(|(_, _, earlier)| earlier.clone())
                .unwrap_or_default();
            let lands = match replaced {
                // Where it was, as it was, unless only blank follows now.
                Some((byte, _, _)) if sql.text[byte..].trim().is_empty() => under,
                Some((byte, gap, _)) => Lands::At { byte, gap, close },
                None => {
                    let sent_at = sql.ask.as_ref().and_then(|ask| ask.lands.as_ref());
                    let at = sent_at.map(|lands| landed_at(dialect, lands, &statements, &sql.text));
                    let split = (statements.as_slice(), tokens.as_slice());
                    match at.and_then(|at| landing(split, &sql.text, at)) {
                        Some((byte, unterminated)) => Lands::At {
                            byte,
                            gap: match unterminated {
                                true => "\n;\n\n",
                                false => "\n\n",
                            }
                            .to_owned(),
                            close,
                        },
                        None => under,
                    }
                }
            };
            Some((conn, sql, shown, (lands, earlier)))
        });
        let (conn, sql, shown, lands) = found?;
        let phase = match result {
            Ok(AskAnswered {
                answer:
                    Answer {
                        question: Some(question),
                        ..
                    },
                ..
            }) => AskPhase::Choosing {
                question,
                picked: 0,
            },
            Ok(answered) if answered.answer.sql.trim().is_empty() => {
                AskPhase::Said(answered.answer.says)
            }
            Ok(answered) => {
                put_block(sql, answered, shown, lands);
                return Some(conn);
            }
            Err(AskFailure::Key(TestFailed::NoKey)) => AskPhase::NotSetUp,
            // Stopped from elsewhere while the field is open: the line is
            // the person's to send again.
            Err(AskFailure::Cancelled) => AskPhase::Typing,
            Err(failure) => AskPhase::Failed(failure),
        };
        if let Some(ask) = &mut sql.ask {
            ask.phase = phase;
        }
        Some(conn)
    }

    /// Points the question's card at the choice after the one it points
    /// at, or with `back` the one before, wrapping.
    fn move_choice(&mut self, tab: ConnTabId, id: TabId, back: bool) {
        let Some(Ask {
            phase: AskPhase::Choosing { question, picked },
            ..
        }) = self.sql_tab_mut(tab, id).and_then(|sql| sql.ask.as_mut())
        else {
            return;
        };
        let count = question.choices.len().max(1);
        *picked = match back {
            true => (*picked + count - 1) % count,
            false => (*picked + 1) % count,
        };
    }

    /// Remembers the choice `at`, else the one pointed at, for the
    /// connection, and sends the field's line again with it.
    fn choose_reading(&mut self, tab: ConnTabId, id: TabId, at: Option<usize>) {
        let Some(conn) = self
            .workspace(tab)
            .map(|workspace| workspace.conn_id.clone())
        else {
            return;
        };
        let Some(Ask {
            phase: AskPhase::Choosing { question, picked },
            ..
        }) = self.sql_tab_mut(tab, id).and_then(|sql| sql.ask.as_mut())
        else {
            return;
        };
        let at = at.unwrap_or(*picked);
        let Some(choice) = question.choices.get(at) else {
            return;
        };
        // The pick shows as picked, should the request not go now (the
        // connection is down): Enter sends it then.
        *picked = at;
        let reading = crate::assistant::readings::Reading {
            phrase: question.phrase.clone(),
            reading: choice.reading.clone(),
        };
        self.remember_reading(&conn.0, reading);
        // What is sent, where it shows in another editor of the
        // connection, now has the reading.
        self.show_again_what_is_sent(&conn, Some((tab, id)));
        self.send_ask(tab, id);
    }

    /// Drops the question: the field is the person's again, with its line.
    fn drop_question(&mut self, tab: ConnTabId, id: TabId) {
        let Some(ask) = self.sql_tab_mut(tab, id).and_then(|sql| sql.ask.as_mut()) else {
            return;
        };
        if matches!(ask.phase, AskPhase::Choosing { .. }) {
            ask.phase = AskPhase::Typing;
            ask.focus = true;
        }
    }

    /// Closes the field and gives the keys back to the editor. A request
    /// it waits for is cancelled; one already with the provider is not
    /// taken back, and its answer is dropped.
    fn close_ask(&mut self, tab: ConnTabId, id: TabId) {
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        let session = workspace.session;
        let Some(sql) = workspace.sql_tab_mut(id) else {
            return;
        };
        let Some(ask) = sql.ask.take() else {
            return;
        };
        sql.focus_editor = true;
        if let AskPhase::Waiting { request, .. } = ask.phase {
            self.backend.send(Command::Cancel { session, request });
        }
        if let Some(WhatIsSent::Reading { request, .. }) = ask.sent {
            self.backend.send(Command::Cancel { session, request });
        }
    }

    /// Keeps the block: it is the script's from here on, and the cursor
    /// goes to its end. With `run` it is run alone, as a selection is: in
    /// the tab's own mode, limit and timeout. Not where the assistant
    /// flagged it as changing data: that one is kept and left to the
    /// person to run.
    fn accept_ai(&mut self, tab: ConnTabId, id: TabId, run: bool) {
        let Some(sql) = self.sql_tab_mut(tab, id) else {
            return;
        };
        let Some(suggestion) = sql.suggestion.take() else {
            return;
        };
        // Typed in since: it is the person's already.
        if suggestion.with != sql.text {
            return;
        }
        let range = suggestion.range;
        sql.cursor = range.end;
        sql.go_to = Some(range.end);
        sql.focus_editor = true;
        if !run || suggestion.changes_data {
            return;
        }
        sql.selected = Some(range);
        self.apply_action(Action::RunSql {
            tab,
            sql_tab: id,
            all: false,
        });
        // The editor's own selection is none: its cursor is put after
        // the block.
        if let Some(sql) = self.sql_tab_mut(tab, id) {
            sql.selected = None;
        }
    }

    /// Takes the block out again, with the newlines put before it: the
    /// script is as it was, byte for byte.
    fn discard_ai(&mut self, tab: ConnTabId, id: TabId) {
        let Some(sql) = self.sql_tab_mut(tab, id) else {
            return;
        };
        let Some(suggestion) = sql.suggestion.take() else {
            return;
        };
        // Typed in since: it is the person's, and stays.
        if suggestion.with != sql.text || sql.text.get(suggestion.added.clone()).is_none() {
            return;
        }
        let before = sql.text.clone();
        sql.text.replace_range(suggestion.added.clone(), "");
        sql.pending_block.get_or_insert(before);
        sql.cursor = suggestion.added.start;
        sql.go_to = Some(suggestion.added.start);
        sql.selected = None;
        sql.focus_editor = true;
    }

    /// A suggested block the script was typed in since is accepted: the
    /// script is no longer the one it was put under. Called as each
    /// action ends.
    pub(super) fn follow_suggestions(&mut self) {
        for tab in &mut self.tabs {
            let crate::model::ConnTabContent::Workspace(workspace) = &mut tab.content else {
                continue;
            };
            for sql in workspace.sql_tabs_mut() {
                if sql
                    .suggestion
                    .as_ref()
                    .is_some_and(|suggestion| suggestion.with != sql.text)
                {
                    sql.suggestion = None;
                }
            }
        }
    }

    /// The open fields follow what a look said of the key: one waiting
    /// for a line says the assistant is not set up where the keyring has
    /// no key. Called as the backend answers about the key.
    pub(super) fn asks_follow_the_key(&mut self) {
        if !self.assistant.lacks_key() {
            return;
        }
        for tab in &mut self.tabs {
            let crate::model::ConnTabContent::Workspace(workspace) = &mut tab.content else {
                continue;
            };
            for sql in workspace.sql_tabs_mut() {
                if let Some(ask) = &mut sql.ask
                    && ask.phase == AskPhase::Typing
                {
                    ask.phase = AskPhase::NotSetUp;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tabletist_db::agent::{ColumnName, Refusal, TableName, Tables};
    use tabletist_db::{ObjectKind, ObjectRef};

    use crate::assistant::ask::{Answer, AskFailed, Used};
    use crate::assistant::payload::Sent;
    use crate::backend::{
        AskAnswered, AskFailure, AskJob, AssistantCommand, AssistantEvent, Command, Event, KeyFrom,
        Previewed, RequestId, SessionId, TestFailed,
    };
    use crate::managed::{Managed, Match, Policy, Rule};
    use crate::model::{Action, AskPhase, ConnTabId, SessionStatus, SqlTab, TabId, WhatIsSent};
    use crate::settings::AiKeyFrom;
    use crate::testing::{Harness, fixture_connection, fixture_objects};

    /// A SQL editor on `tab`, with the assistant on.
    fn editor_on(harness: &mut Harness, tab: ConnTabId) -> TabId {
        harness.app.settings.ai_enabled = true;
        harness.app.apply(Action::NewSqlTab(tab));
        harness.app.workspace(tab).unwrap().active_tab.unwrap()
    }

    /// A SQL editor on the fixture connection, with the assistant on.
    fn editor() -> (Harness, ConnTabId, TabId) {
        let mut harness = Harness::new();
        let tab = harness.connect_fake();
        let id = editor_on(&mut harness, tab);
        (harness, tab, id)
    }

    fn sql(harness: &Harness, tab: ConnTabId, id: TabId) -> &SqlTab {
        harness.app.workspace(tab).unwrap().sql_tab(id).unwrap()
    }

    fn sql_mut(harness: &mut Harness, tab: ConnTabId, id: TabId) -> &mut SqlTab {
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.sql_tab_mut(id).unwrap()
    }

    fn phase(harness: &Harness, tab: ConnTabId, id: TabId) -> Option<&AskPhase> {
        sql(harness, tab, id).ask.as_ref().map(|ask| &ask.phase)
    }

    /// The Asks sent, oldest first.
    fn asks(harness: &Harness) -> Vec<(SessionId, RequestId, &AskJob)> {
        let sent = harness.app.backend.sent.iter();
        sent.filter_map(|command| match command {
            Command::Ask {
                session,
                request,
                ask,
            } => Some((*session, *request, &**ask)),
            _ => None,
        })
        .collect()
    }

    /// The statements of the runs sent, oldest first, each as its texts.
    fn runs(harness: &Harness) -> Vec<Vec<String>> {
        let sent = harness.app.backend.sent.iter();
        sent.filter_map(|command| match command {
            Command::RunSql { statements, .. } => Some(
                statements
                    .iter()
                    .map(|statement| statement.text.clone())
                    .collect(),
            ),
            _ => None,
        })
        .collect()
    }

    /// Opens the field, types `line` in it and sends it: the session and
    /// the request it went as.
    fn ask(harness: &mut Harness, tab: ConnTabId, id: TabId, line: &str) -> (SessionId, RequestId) {
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        sql_mut(harness, tab, id).ask.as_mut().unwrap().line = line.into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(harness).last().expect("an Ask was sent");
        (session, request)
    }

    fn answered(
        harness: &mut Harness,
        (session, request): (SessionId, RequestId),
        result: Result<AskAnswered, AskFailure>,
    ) {
        harness.app.apply(Action::Backend(Event::Asked {
            session,
            request,
            result,
        }));
    }

    /// The assistant's answer: `sql`, and whether it says it changes data.
    fn answer(sql: &str, changes_data: bool) -> AskAnswered {
        AskAnswered {
            answer: Answer {
                sql: sql.into(),
                says: "What it does.".into(),
                assumed: Vec::new(),
                changes_data,
                question: None,
                used: Used {
                    tokens_in: 900,
                    tokens_out: 40,
                },
            },
            sent: Sent {
                names: 3,
                ..Sent::default()
            },
            took: Duration::from_millis(1_200),
        }
    }

    /// Asks `line` over `script` and gets `block` back as a suggestion.
    fn suggested(
        harness: &mut Harness,
        tab: ConnTabId,
        id: TabId,
        script: &str,
        block: &str,
        changes_data: bool,
    ) {
        sql_mut(harness, tab, id).text = script.into();
        let asked = ask(harness, tab, id, "the second one");
        answered(harness, asked, Ok(answer(block, changes_data)));
    }

    #[test]
    fn ask_sends_the_named_tables_the_listed_names_and_both_sources() {
        let mut harness = Harness::new();
        let mut saved = fixture_connection();
        saved.agents.tables = Tables::AllExcept(vec![TableName {
            schema: None,
            name: "active_users".into(),
        }]);
        saved.agents.masked = vec![ColumnName {
            schema: None,
            table: "users".into(),
            column: "email".into(),
        }];
        let tab = harness.connect_with(saved, fixture_objects());
        let phone = ColumnName {
            schema: None,
            table: "users".into(),
            column: "phone".into(),
        };
        harness.app.managed = Managed::Read {
            path: "/etc/tabletist/managed.toml".into(),
            policy: Policy {
                allowed: true,
                unmatched_off: false,
                log_days_min: None,
                rules: vec![Rule {
                    name: "Local".into(),
                    matches: Match {
                        driver: Some("sqlite".into()),
                        ..Match::default()
                    },
                    read_only: false,
                    access_max: None,
                    rows_max: None,
                    timeout_max_secs: None,
                    proposals_forbidden: false,
                    proposal_rows_max: None,
                    proposal_pending_max: None,
                    hidden: Vec::new(),
                    visible_only: None,
                    masked: vec![phone.clone()],
                    redis: Default::default(),
                }],
            },
            locked: true,
        };
        let id = editor_on(&mut harness, tab);
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.server_version.value = Some("SQLite 3.46.0".into());
        let session = workspace.session;
        sql_mut(&mut harness, tab, id).text = "select * from users;".into();
        let before = harness.app.backend.sent.len();

        let (sent_on, request) = ask(&mut harness, tab, id, "the orders of each user");

        assert_eq!(sent_on, session);
        let asks = asks(&harness);
        let [(_, _, job)] = asks[..] else {
            panic!("{} asks sent", asks.len());
        };
        let main = |name: &str| ObjectRef::new("main", name);
        // The request's own first, then the script's.
        assert_eq!(
            job.tables,
            [
                (main("orders"), ObjectKind::Table),
                (main("users"), ObjectKind::Table)
            ]
        );
        assert_eq!(
            job.listed,
            [main("active_users"), main("orders"), main("users")]
        );
        assert_eq!(
            job.sources.person.tables,
            Tables::AllExcept(vec![TableName {
                schema: None,
                name: "active_users".into(),
            }])
        );
        assert_eq!(job.sources.person.masked.len(), 1);
        assert_eq!(job.sources.person.masked[0].column, "email");
        let [rule] = &job.sources.administrator[..] else {
            panic!("{} rules sent", job.sources.administrator.len());
        };
        assert_eq!(rule.masked, [phone]);
        assert_eq!(job.engine, "SQLite");
        assert_eq!(job.version.as_deref(), Some("3.46.0"));
        assert_eq!(job.home, "main");
        assert_eq!(job.model, crate::assistant::DEFAULT_MODEL);
        assert_eq!(job.base, harness.app.assistant_url);
        assert_eq!(job.from, KeyFrom::Keyring);
        assert_eq!(job.script, "select * from users;");
        assert_eq!(job.text, "the orders of each user");
        // Written to the agents' log, under the connection's id and name.
        assert_eq!(job.log, Some(harness.app.dirs.agents_log_file()));
        let workspace = harness.app.workspace(tab).unwrap();
        assert_eq!(
            job.connection,
            (workspace.conn_id.0.clone(), workspace.name.clone())
        );
        assert!(!job.connection.0.is_empty());
        assert!(matches!(
            phase(&harness, tab, id),
            Some(AskPhase::Waiting { request: waits, .. }) if *waits == request
        ));
        // A second Enter while it waits asks nothing more.
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let since = &harness.app.backend.sent[before..];
        let asked = since
            .iter()
            .filter(|command| matches!(command, Command::Ask { .. }));
        assert_eq!(asked.count(), 1);
    }

    #[test]
    fn the_context_is_what_goes_without_what_either_setting_hides_by_name() {
        use super::{Context, Listed};
        use tabletist_db::agent::{Source, Sources};
        let main = |name: &str| ObjectRef::new("main", name);
        let listed = Listed {
            home: "main".into(),
            known: ["active_users", "orders", "payments", "users"]
                .map(|name| (main(name), ObjectKind::Table))
                .into(),
        };
        let hides = |name: &str| {
            Tables::AllExcept(vec![TableName {
                schema: None,
                name: name.into(),
            }])
        };
        let line = "the orders and payments of each user";
        let script = "select * from users;";
        // Nothing hidden: the line's tables first, then the script's, and
        // the one name left beside them, counted as it is.
        let open = Context::of(&listed, &Sources::default(), &[], line, script);
        assert_eq!(
            open.tables,
            [main("orders"), main("payments"), main("users")]
        );
        assert_eq!((open.names, open.exact), (1, true));
        assert_eq!(open.home, "main");
        // The person hides one and a rule of the administrator's another:
        // neither is a table of the line, nor a name beside them.
        let sources = Sources {
            person: Source {
                tables: hides("orders"),
                masked: Vec::new(),
            },
            administrator: vec![Source {
                tables: hides("active_users"),
                masked: Vec::new(),
            }],
            policy_unread: false,
        };
        let kept = Context::of(&listed, &sources, &[], line, script);
        assert_eq!(kept.tables, [main("payments"), main("users")]);
        assert_eq!((kept.names, kept.exact), (0, false));
        // A masked column and no hidden table: the session guards the
        // connection all the same, and drops the names only it knows
        // (a system schema's, a relation it cannot read into). Every
        // table of the line is shown, and the count is not said exact.
        let masks = Sources {
            person: Source {
                tables: Tables::All,
                masked: vec![ColumnName {
                    schema: None,
                    table: "users".into(),
                    column: "email".into(),
                }],
            },
            administrator: Vec::new(),
            policy_unread: false,
        };
        let masked = Context::of(&listed, &masks, &[], line, script);
        assert_eq!(masked.tables, open.tables);
        assert_eq!((masked.names, masked.exact), (1, false));
    }

    #[test]
    fn ask_does_nothing_when_the_assistant_is_off_or_on_redis() {
        let (mut harness, tab, id) = editor();
        harness.app.settings.ai_enabled = false;
        let before = harness.app.backend.sent.len();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        assert_eq!(sql(&harness, tab, id).ask, None);
        assert_eq!(harness.app.backend.sent.len(), before);

        // An empty line sends nothing, where the field does open.
        harness.app.settings.ai_enabled = true;
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::Typing));
        assert!(sql(&harness, tab, id).ask.as_ref().unwrap().focus);
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "  ".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        assert!(asks(&harness).is_empty());
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::Typing));

        // Redis has no SQL to write.
        let mut harness = Harness::new();
        let tab = harness.connect_redis();
        harness.app.settings.ai_enabled = true;
        let id = harness.add_sql_tab(tab);
        let before = harness.app.backend.sent.len();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        assert_eq!(sql(&harness, tab, id).ask, None);
        assert_eq!(harness.app.backend.sent.len(), before);
    }

    #[test]
    fn an_answer_lands_under_the_script_and_the_script_is_untouched() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).focus_editor = false;
        suggested(&mut harness, tab, id, "select 1;", "select 2;", false);

        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, "select 1;\n\n-- ✦ the second one\nselect 2;");
        let suggestion = editor.suggestion.as_ref().expect("a suggestion");
        let end = editor.text.len();
        assert_eq!(suggestion.range, end - 9..end);
        assert_eq!(&editor.text[suggestion.range.clone()], "select 2;");
        assert_eq!(suggestion.added, 9..end);
        assert_eq!(suggestion.with, editor.text);
        assert_eq!(suggestion.says, "What it does.");
        assert_eq!(suggestion.asked, "the second one");
        assert!(!suggestion.changes_data);
        assert_eq!(suggestion.sent.names, 3);
        assert_eq!(suggestion.used.tokens_out, 40);
        assert_eq!(suggestion.took, Duration::from_millis(1_200));
        // The field is gone, the cursor goes to the block, and the editor
        // is handed the script as it was, for its undo history. The
        // keyboard is not asked for: the editor takes it or leaves it
        // as it draws the block, by where it is then.
        assert_eq!(editor.ask, None);
        assert_eq!(editor.go_to, Some(suggestion.range.start));
        assert!(!editor.focus_editor);
        assert_eq!(editor.pending_block.as_deref(), Some("select 1;"));
        // What is kept of the editor is the script alone: opened again,
        // it would not know the block, and a run would take it too.
        assert_eq!(editor.script(), "select 1;");
        let kept = crate::scripts::Window::of(harness.app.workspace(tab).unwrap());
        assert_eq!(kept.editors[0].text, "select 1;");
        // Neither prints the script, the block or the assistant's words.
        let printed = format!("{editor:?}");
        assert!(!printed.contains("select 1"), "{printed}");
        assert!(!printed.contains("select 2"), "{printed}");
        assert!(!printed.contains("What it does"), "{printed}");
        assert!(!printed.contains("the second one"), "{printed}");
    }

    #[test]
    fn an_answer_with_no_sql_is_said_in_the_field_and_the_script_is_untouched() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select 1;".into();
        let asked = ask(&mut harness, tab, id, "the weather tomorrow");
        let mut none = answer("", false);
        none.answer.says = "There is no table of weather.".into();
        answered(&mut harness, asked, Ok(none));

        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, "select 1;");
        assert_eq!(editor.suggestion, None);
        assert_eq!(editor.pending_block, None);
        let ask = editor.ask.as_ref().expect("the field stays");
        assert_eq!(
            ask.phase,
            AskPhase::Said("There is no table of weather.".into())
        );
        // The line stays, to be put another way.
        assert_eq!(ask.line, "the weather tomorrow");
        let printed = format!("{ask:?}");
        assert!(!printed.contains("weather"), "{printed}");
    }

    #[test]
    fn a_failed_ask_leaves_the_script_untouched() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select 1;".into();
        let asked = ask(&mut harness, tab, id, "the second one");
        answered(
            &mut harness,
            asked,
            Err(AskFailure::Ask(AskFailed::Declined)),
        );
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, "select 1;");
        assert_eq!(editor.suggestion, None);
        assert_eq!(
            phase(&harness, tab, id),
            Some(&AskPhase::Failed(AskFailure::Ask(AskFailed::Declined)))
        );

        // The same line can be sent again, and what the database says of
        // the schema is told as well, without being printed.
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        assert_eq!(asks(&harness).len(), 2);
        let (session, request, _) = *asks(&harness).last().unwrap();
        answered(
            &mut harness,
            (session, request),
            Err(AskFailure::Schema("no such table: secret_plans".into())),
        );
        assert_eq!(sql(&harness, tab, id).text, "select 1;");
        let failed = phase(&harness, tab, id).unwrap();
        assert!(matches!(failed, AskPhase::Failed(AskFailure::Schema(_))));
        assert!(!format!("{failed:?}").contains("secret_plans"));
        // Nor a key command's words or the keyring's, which may echo the
        // key or name the account.
        for (failure, named) in [
            (TestFailed::Command("sk-echoed by pass".into()), "Command"),
            (TestFailed::Keyring("no entry for igor".into()), "Keyring"),
        ] {
            let printed = format!("{:?}", AskPhase::Failed(AskFailure::Key(failure)));
            assert!(printed.contains(named), "{printed}");
            assert!(!printed.contains("echoed"), "{printed}");
            assert!(!printed.contains("igor"), "{printed}");
        }
    }

    #[test]
    fn an_ask_is_refused_where_the_administrators_rules_cannot_be_read() {
        let (mut harness, tab, id) = editor();
        harness.app.managed = Managed::Unreadable {
            path: "/etc/tabletist/managed.toml".into(),
            problem: "line 3 is no rule".into(),
        };
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "the orders".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        assert!(asks(&harness).is_empty());
        let refused = Refusal::PolicyNeedsFixing.to_string();
        assert_eq!(
            phase(&harness, tab, id),
            Some(&AskPhase::Failed(AskFailure::Refused(refused)))
        );
        // The line stays, and Enter again is refused again.
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        assert!(asks(&harness).is_empty());
        assert_eq!(
            sql(&harness, tab, id).ask.as_ref().unwrap().line,
            "the orders"
        );
    }

    #[test]
    fn an_ask_is_refused_where_the_connection_is_no_longer_saved() {
        let (mut harness, tab, id) = editor();
        let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
        harness.app.connections.remove(&conn);
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "the orders".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        // Its hidden tables and masked columns went with it: nothing goes
        // without them.
        assert!(asks(&harness).is_empty());
        assert!(matches!(
            phase(&harness, tab, id),
            Some(AskPhase::Failed(AskFailure::Refused(_)))
        ));
    }

    #[test]
    fn an_ask_wakes_an_idle_tab_and_goes_to_its_new_session() {
        let (mut harness, tab, id) = editor();
        let workspace = harness.app.workspace(tab).unwrap();
        let (used, old) = (workspace.used, workspace.session);
        harness.app.close_idle(used + Duration::from_secs(30 * 60));
        assert!(matches!(
            harness.app.workspace(tab).unwrap().status,
            SessionStatus::Idle
        ));

        let (sent_on, request) = ask(&mut harness, tab, id, "the orders");

        let session = harness.app.workspace(tab).unwrap().session;
        assert_ne!(session, old);
        assert_eq!(sent_on, session);
        let sent = &harness.app.backend.sent;
        let connect = sent
            .iter()
            .position(|c| matches!(c, Command::Connect { session: s, .. } if *s == session));
        let asked = sent
            .iter()
            .position(|c| matches!(c, Command::Ask { session: s, .. } if *s == session));
        assert!(connect.is_some() && connect < asked);
        assert!(matches!(
            phase(&harness, tab, id),
            Some(AskPhase::Waiting { request: waits, .. }) if *waits == request
        ));
    }

    /// "What is sent?" is read again by itself as what may go changes: not
    /// where that would have 1Password asked. It closes. An Ask that waited
    /// for a connect given up is the person's to send again.
    #[test]
    fn what_is_sent_never_wakes_a_tab_that_asks_1password() {
        let (mut harness, tab, id) = editor();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "the orders".into();
        harness.app.show_what_is_sent(tab, id);
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.password_mode = crate::connections::PasswordMode::OnePassword;
        workspace.onepassword = Some(crate::connections::onepassword::fixture());
        let used = workspace.used;
        // Shown, it is no longer waited for, and the session goes.
        let Some(WhatIsSent::Reading { to, .. }) = sql_mut(&mut harness, tab, id)
            .ask
            .as_mut()
            .unwrap()
            .sent
            .take()
        else {
            panic!("it is read");
        };
        harness.app.close_idle(used + Duration::from_secs(30 * 60));
        // As one read under other rules.
        let mut to = to;
        to.allowed.session = SessionId(u64::MAX - 1);
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().sent = Some(WhatIsSent::Reading {
            request: RequestId(u64::MAX - 1),
            to,
        });
        let connects = |harness: &Harness| {
            let sent = harness.app.backend.sent.iter();
            sent.filter(|c| matches!(c, Command::Connect { .. }))
                .count()
        };
        let before = connects(&harness);
        harness.settle();
        assert_eq!(connects(&harness), before);
        let field = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(field.sent.is_none());
        assert_eq!(field.line, "the orders");

        ask(&mut harness, tab, id, "the orders");
        assert_eq!(connects(&harness), before + 1);
        harness.app.apply(Action::CancelReopening(tab));
        harness.settle();
        assert_eq!(connects(&harness), before + 1);
        let field = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert_eq!(field.phase, AskPhase::Typing);
        assert_eq!(field.line, "the orders");
    }

    #[test]
    fn an_ask_is_not_sent_to_a_session_that_takes_no_commands() {
        let (mut harness, tab, id) = editor();
        harness.app.workspace_mut(tab).unwrap().status = SessionStatus::Cancelled;
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "the orders".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        assert!(asks(&harness).is_empty());
        // The field is as it was: Enter can be pressed again.
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert_eq!(ask.phase, AskPhase::Typing);
        assert_eq!(ask.line, "the orders");
    }

    #[test]
    fn an_answer_finds_its_field_after_the_session_was_replaced() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select 1;".into();
        let asked = ask(&mut harness, tab, id, "the second one");
        // The tab connected again since, as a wake does: a new session.
        harness.app.workspace_mut(tab).unwrap().session = SessionId(u64::MAX - 1);
        answered(
            &mut harness,
            asked,
            Err(AskFailure::Schema("the session is gone".into())),
        );
        assert!(matches!(
            phase(&harness, tab, id),
            Some(AskPhase::Failed(AskFailure::Schema(_)))
        ));

        // And an answer with a statement lands all the same.
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        harness.app.workspace_mut(tab).unwrap().session = SessionId(u64::MAX - 2);
        answered(
            &mut harness,
            (session, request),
            Ok(answer("select 2;", false)),
        );
        assert_eq!(
            sql(&harness, tab, id).text,
            "select 1;\n\n-- ✦ the second one\nselect 2;"
        );
        assert_eq!(sql(&harness, tab, id).ask, None);
    }

    #[test]
    fn a_cancelled_ask_gives_the_line_back_to_type() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select 1;".into();
        let asked = ask(&mut harness, tab, id, "the second one");
        answered(&mut harness, asked, Err(AskFailure::Cancelled));
        let editor = sql(&harness, tab, id);
        let ask = editor.ask.as_ref().expect("the field stays");
        assert_eq!(ask.phase, AskPhase::Typing);
        assert_eq!(ask.line, "the second one");
        assert_eq!(editor.text, "select 1;");
        assert_eq!(editor.suggestion, None);
    }

    #[test]
    fn ask_ai_on_an_open_field_reads_again_whether_a_key_is_set_up() {
        let (mut harness, tab, id) = editor();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let Some(Command::Assistant(AssistantCommand::Look { asked, .. })) =
            harness.app.backend.sent.last()
        else {
            panic!("expected a look");
        };
        let look = *asked;
        harness
            .app
            .apply(Action::Backend(Event::Assistant(AssistantEvent::Looked {
                asked: look,
                hint: Ok(None),
            })));
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::NotSetUp));
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "kept".into();

        // A key is set up in Settings, and the key is pressed again.
        harness.app.settings.ai_key_from = AiKeyFrom::Command;
        harness.app.settings.ai_key_command = vec!["pass".into(), "ai".into()];
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert_eq!(ask.phase, AskPhase::Typing);
        assert_eq!(ask.line, "kept");
        assert!(ask.focus);

        // What the field says of a request is not taken away by the key.
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().phase =
            AskPhase::Said("No table of that.".into());
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        assert_eq!(
            phase(&harness, tab, id),
            Some(&AskPhase::Said("No table of that.".into()))
        );
    }

    #[test]
    fn a_block_the_script_moved_away_from_is_not_accepted_run_or_discarded() {
        // The editor writes the script itself for Backspace, a paste, a
        // cut, an undo and Vim's edits, with no action in between.
        let moved = "select 1;\n\nselect 2";
        let acts = |tab, sql_tab| {
            [
                Action::AcceptAi {
                    tab,
                    sql_tab,
                    run: false,
                },
                Action::AcceptAi {
                    tab,
                    sql_tab,
                    run: true,
                },
                Action::DiscardAi { tab, sql_tab },
            ]
        };
        for at in 0..3 {
            let (mut harness, tab, id) = editor();
            suggested(&mut harness, tab, id, "select 1;", "select 2;", false);
            let editor = sql_mut(&mut harness, tab, id);
            editor.text = moved.into();
            let (cursor, go_to) = (editor.cursor, editor.go_to);
            assert_eq!(editor.suggested(), None);
            let act = acts(tab, id).into_iter().nth(at).unwrap();
            harness.app.apply(act);
            let editor = sql(&harness, tab, id);
            assert_eq!(editor.text, moved, "{at}");
            assert_eq!(editor.suggestion, None, "{at}");
            assert_eq!((editor.cursor, editor.go_to), (cursor, go_to), "{at}");
            assert_eq!(editor.selected, None, "{at}");
            assert!(runs(&harness).is_empty(), "{at}");
            assert!(!editor.is_running(), "{at}");
        }
    }

    #[test]
    fn a_block_goes_under_a_script_of_many_bytes_a_letter_and_comes_out_again() {
        let script = "-- заказы за день\nselect 1; -- ☕";
        let (mut harness, tab, id) = editor();
        suggested(&mut harness, tab, id, script, "select 'да';", false);
        let editor = sql(&harness, tab, id);
        assert_eq!(
            editor.text,
            format!("{script}\n\n-- ✦ the second one\nselect 'да';")
        );
        let suggestion = editor.suggested().expect("a suggestion");
        assert_eq!(&editor.text[suggestion.range.clone()], "select 'да';");
        assert_eq!(suggestion.added, script.len()..editor.text.len());
        assert_eq!(editor.go_to, Some(suggestion.range.start));
        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, script);
        assert_eq!(editor.suggestion, None);
        assert_eq!(editor.go_to, Some(script.len()));
        assert_eq!(editor.pending_block.as_deref(), Some(script));
    }

    #[test]
    fn a_script_the_app_replaces_leaves_no_block_and_nothing_for_the_undo_history() {
        let (mut harness, tab, id) = editor();
        suggested(&mut harness, tab, id, "select 1;", "select 2;", false);
        let editor = sql_mut(&mut harness, tab, id);
        assert!(editor.suggestion.is_some() && editor.pending_block.is_some());
        editor.replace_text("select 3;".into());
        assert_eq!(editor.text, "select 3;");
        assert_eq!(editor.suggestion, None);
        assert_eq!(editor.pending_block, None);
    }

    #[test]
    fn accept_keeps_the_block_and_accept_and_run_runs_the_block_alone() {
        let (mut harness, tab, id) = editor();
        suggested(&mut harness, tab, id, "select 1;", "select 2;", false);
        let range = sql(&harness, tab, id)
            .suggestion
            .as_ref()
            .unwrap()
            .range
            .clone();
        harness.app.apply(Action::AcceptAi {
            tab,
            sql_tab: id,
            run: false,
        });
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.suggestion, None);
        assert_eq!(editor.text, "select 1;\n\n-- ✦ the second one\nselect 2;");
        assert_eq!(editor.go_to, Some(range.end));
        assert!(runs(&harness).is_empty());

        // The next one is accepted and run: it alone, not the script.
        let script = sql(&harness, tab, id).text.clone();
        suggested(&mut harness, tab, id, &script, "select 3;", false);
        harness.app.apply(Action::AcceptAi {
            tab,
            sql_tab: id,
            run: true,
        });
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.suggestion, None);
        assert_eq!(
            editor.text,
            "select 1;\n\n-- ✦ the second one\nselect 2;\n\n-- ✦ the second one\nselect 3;"
        );
        assert_eq!(runs(&harness), [vec!["select 3".to_owned()]]);
        assert!(editor.is_running());
        // The selection the run was sent with is not left behind.
        assert_eq!(editor.selected, None);
    }

    #[test]
    fn accept_and_run_does_not_run_a_block_flagged_as_changing_data() {
        let (mut harness, tab, id) = editor();
        suggested(
            &mut harness,
            tab,
            id,
            "select 1;",
            "delete from users;",
            true,
        );
        assert!(
            sql(&harness, tab, id)
                .suggestion
                .as_ref()
                .unwrap()
                .changes_data
        );
        harness.app.apply(Action::AcceptAi {
            tab,
            sql_tab: id,
            run: true,
        });
        let editor = sql(&harness, tab, id);
        // Accepted, as the plain accept does, and nothing runs.
        assert_eq!(editor.suggestion, None);
        assert_eq!(
            editor.text,
            "select 1;\n\n-- ✦ the second one\ndelete from users;"
        );
        assert!(runs(&harness).is_empty());
        assert!(!editor.is_running());
    }

    #[test]
    fn run_and_run_all_leave_out_a_waiting_block_flagged_as_changing_data() {
        let (mut harness, tab, id) = editor();
        suggested(
            &mut harness,
            tab,
            id,
            "select 1;",
            "delete from users;",
            true,
        );
        // The cursor is in the block: Run finds nothing of the person's.
        let run = |all| Action::RunSql {
            tab,
            sql_tab: id,
            all,
        };
        harness.app.apply(run(false));
        assert!(runs(&harness).is_empty());
        harness.app.apply(run(true));
        assert_eq!(runs(&harness), [["select 1"]]);
        // The block still waits for its answer.
        assert!(sql(&harness, tab, id).suggested().is_some());
        // A script with no `;` of its own still runs: the one put after
        // it is the block's.
        let (mut harness, tab, id) = editor();
        suggested(
            &mut harness,
            tab,
            id,
            "select 1",
            "delete from users;",
            true,
        );
        harness.app.apply(run(true));
        assert_eq!(runs(&harness), [["select 1"]]);
        // A comment the script ends with joins the block's statement,
        // which is the block's all the same.
        for script in ["-- inspect users", "select 1;\n-- inspect users"] {
            let (mut harness, tab, id) = editor();
            suggested(&mut harness, tab, id, script, "delete from users;", true);
            harness.app.apply(run(true));
            let ran: Vec<String> = runs(&harness).concat();
            assert!(!ran.iter().any(|text| text.contains("delete")), "{ran:?}");
        }
    }

    #[test]
    fn the_statements_after_a_waiting_block_between_them_are_the_persons() {
        let run = |tab, id, all| Action::RunSql {
            tab,
            sql_tab: id,
            all,
        };
        for (script, block) in [
            ("select 1;\nselect 3;", "delete from users"),
            ("select 1; -- one\nselect 3;", "delete from users"),
            // A comment after the block's `;` starts the next statement,
            // which is the person's all the same.
            ("select 1;\nselect 3;", "delete from users; -- old rows"),
            ("select 1; select 3;", "delete from users; -- old rows"),
            ("select 1;\nselect 3;", "delete from users; /* old rows */"),
        ] {
            let (mut harness, tab, id) = editor();
            let editor = sql_mut(&mut harness, tab, id);
            editor.text = script.into();
            editor.cursor = 0;
            let asked = ask(&mut harness, tab, id, "the second one");
            answered(&mut harness, asked, Ok(answer(block, true)));
            let text = sql(&harness, tab, id).text.clone();
            assert!(text.ends_with("select 3;"), "{text:?}");
            harness.app.apply(run(tab, id, true));
            // What ran, the comment a statement starts with aside.
            let ran = |harness: &Harness| -> Vec<Vec<String>> {
                let code = |text: &String| text.lines().last().unwrap_or("").trim().to_owned();
                runs(harness)
                    .iter()
                    .map(|statements| statements.iter().map(code).collect())
                    .collect()
            };
            let at = format!("{script:?} with {block:?}");
            assert_eq!(ran(&harness), [["select 1", "select 3"]], "{at}");
            // Run and Explain on the statement after the block.
            sql_mut(&mut harness, tab, id).cursor = text.len() - 2;
            harness.app.apply(run(tab, id, false));
            assert_eq!(ran(&harness).last().unwrap(), &["select 3"], "{at}");
            harness.app.workspace_mut(tab).unwrap().driver = tabletist_db::Driver::Postgres;
            harness.app.apply(Action::Explain {
                tab,
                sql_tab: id,
                how: Some(tabletist_db::plan::Explain::Estimate),
            });
            let last = ran(&harness).last().unwrap().clone();
            assert_eq!(last.len(), 1, "{at}");
            assert!(last[0].ends_with("select 3"), "{at}: {last:?}");
            assert!(sql(&harness, tab, id).suggested().is_some());
        }
    }

    #[test]
    fn explain_leaves_out_a_waiting_block_flagged_as_changing_data() {
        use tabletist_db::plan::Explain;
        // Explain analyze runs what it explains: a block not yet accepted
        // is no more the person's to explain than to run.
        let (mut harness, tab, id) = editor();
        suggested(
            &mut harness,
            tab,
            id,
            "select 1;",
            "delete from users;",
            true,
        );
        harness.app.workspace_mut(tab).unwrap().driver = tabletist_db::Driver::Postgres;
        // The cursor is in the block: Explain finds nothing of the person's.
        for how in [None, Some(Explain::Analyze), Some(Explain::Estimate)] {
            harness.app.apply(Action::Explain {
                tab,
                sql_tab: id,
                how,
            });
        }
        assert!(runs(&harness).is_empty());
        assert!(harness.app.said.is_none());
        // Accepted, it is the person's.
        harness.app.apply(Action::AcceptAi {
            tab,
            sql_tab: id,
            run: false,
        });
        harness.app.apply(Action::Explain {
            tab,
            sql_tab: id,
            how: Some(Explain::Estimate),
        });
        assert_eq!(
            runs(&harness),
            [["EXPLAIN -- ✦ the second one\ndelete from users"]]
        );
    }

    /// Asks `line` with the cursor at `cursor` in `script`, and gets
    /// `block` back.
    fn suggested_at(
        harness: &mut Harness,
        (tab, id): (ConnTabId, TabId),
        (script, cursor): (&str, usize),
        block: &str,
    ) {
        let editor = sql_mut(harness, tab, id);
        editor.text = script.into();
        editor.cursor = cursor;
        let asked = ask(harness, tab, id, "the second one");
        answered(harness, asked, Ok(answer(block, false)));
    }

    #[test]
    fn an_answer_lands_after_the_statement_the_cursor_was_in() {
        for (script, cursor, block, with) in [
            // Between two statements, with an empty line before it.
            (
                "select 1;\nselect 3;",
                0,
                "select 2;",
                "select 1;\n\n-- ✦ the second one\nselect 2;\nselect 3;",
            ),
            // Spaces after the `;`, and a CRLF line end: at the end of the
            // line, after them.
            (
                "select 1;   \nselect 3;",
                0,
                "select 2;",
                "select 1;   \n\n-- ✦ the second one\nselect 2;\nselect 3;",
            ),
            (
                "select 1;\r\nselect 3;",
                0,
                "select 2;",
                "select 1;\r\n\n-- ✦ the second one\nselect 2;\nselect 3;",
            ),
            // The cursor at the first statement's `;` is in it still.
            (
                "select 1;\nselect 3;",
                9,
                "select 2;",
                "select 1;\n\n-- ✦ the second one\nselect 2;\nselect 3;",
            ),
            // A comment after it on its line stays with it.
            (
                "select 1; -- one\nselect 3;",
                3,
                "select 2;",
                "select 1; -- one\n\n-- ✦ the second one\nselect 2;\nselect 3;",
            ),
            // Two on one line: right after the first.
            (
                "select 1; select 3;",
                0,
                "select 2;",
                "select 1;\n\n-- ✦ the second one\nselect 2; select 3;",
            ),
            // A block with no `;` gets one: the next statement is its own.
            (
                "select 1;\nselect 3;",
                0,
                "select 2",
                "select 1;\n\n-- ✦ the second one\nselect 2;\nselect 3;",
            ),
            // Comments after a statement with no `;` are part of it: under
            // the script, as before.
            (
                "select 1 -- one\n-- two",
                0,
                "select 2;",
                "select 1 -- one\n-- two\n;\n\n-- ✦ the second one\nselect 2;",
            ),
            // A `;` on a line of its own, after a comment: after it.
            (
                "select 1 -- one\n;\nselect 3;",
                0,
                "select 2;",
                "select 1 -- one\n;\n\n-- ✦ the second one\nselect 2;\nselect 3;",
            ),
            // In the last statement: under the script, as before.
            (
                "select 1;\nselect 3;\n",
                12,
                "select 2;",
                "select 1;\nselect 3;\n\n-- ✦ the second one\nselect 2;",
            ),
        ] {
            let (mut harness, tab, id) = editor();
            suggested_at(&mut harness, (tab, id), (script, cursor), block);
            let editor = sql(&harness, tab, id);
            assert_eq!(editor.text, with, "{script:?} at {cursor}");
            let suggestion = editor.suggested().expect("a block");
            let read = &editor.text[suggestion.range.clone()];
            assert_eq!(read.trim_end_matches(';'), block.trim_end_matches(';'));
            assert_eq!(editor.go_to, Some(suggestion.range.start));
            // Discard gives the script back byte for byte.
            harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
            assert_eq!(
                sql(&harness, tab, id).text,
                script,
                "{script:?} at {cursor}"
            );
        }
    }

    #[test]
    fn a_block_never_lands_in_a_comment_and_never_runs_into_the_next_statement() {
        let split = |text: &str| -> Vec<String> {
            let statements = tabletist_db::sql::statements(tabletist_db::Dialect::Sqlite, text);
            statements
                .into_iter()
                .map(|statement| statement.text)
                .collect()
        };
        for (script, block, with) in [
            // A comment that goes on past the statement's line: right
            // after the statement.
            (
                "select 1; /* note\nmore */\nselect 3;",
                "select 2;",
                "select 1;\n\n-- ✦ the second one\nselect 2; /* note\nmore */\nselect 3;",
            ),
            // A block that ends in a line comment, before a statement on
            // the same line: that one on the next line.
            (
                "select 1; select 3;",
                "select 2; -- the second",
                "select 1;\n\n-- ✦ the second one\nselect 2; -- the second\n select 3;",
            ),
            // A block that ends in a line break: the block ends on its
            // last line all the same.
            (
                "select 1;\nselect 3;",
                "select 2;\n",
                "select 1;\n\n-- ✦ the second one\nselect 2;\nselect 3;",
            ),
            // One that ends in `;` and a line comment, at a line's end:
            // the line break there is enough.
            (
                "select 1;\nselect 3;",
                "select 2; -- the second",
                "select 1;\n\n-- ✦ the second one\nselect 2; -- the second\nselect 3;",
            ),
            // A line comment that ends in `*/` runs to the end of its
            // line all the same.
            (
                "select 1; select 3;",
                "select 2; -- note */",
                "select 1;\n\n-- ✦ the second one\nselect 2; -- note */\n select 3;",
            ),
            // A block that ends in a line comment: its `;` on a line of
            // its own.
            (
                "select 1;\nselect 3;",
                "select 2 -- the second",
                "select 1;\n\n-- ✦ the second one\nselect 2 -- the second\n;\nselect 3;",
            ),
            // One that ends in a closed comment: after it.
            (
                "select 1;\nselect 3;",
                "select 2 /* the second */",
                "select 1;\n\n-- ✦ the second one\nselect 2 /* the second */;\nselect 3;",
            ),
        ] {
            let (mut harness, tab, id) = editor();
            suggested_at(&mut harness, (tab, id), (script, 0), block);
            let text = &sql(&harness, tab, id).text;
            assert_eq!(text, with, "{script:?} with {block:?}");
            assert_eq!(split(text).len(), 3, "{text:?}");
        }
    }

    #[test]
    fn a_refine_puts_its_answer_where_the_block_was_after_a_comment_too() {
        let (mut harness, tab, id) = editor();
        let script = "select 1; -- one\nselect 3;";
        suggested_at(&mut harness, (tab, id), (script, 0), "select 2;");
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        answered(
            &mut harness,
            (session, request),
            Ok(answer("select 2, 2;", false)),
        );
        assert_eq!(
            sql(&harness, tab, id).text,
            "select 1; -- one\n\n-- ✦ the second one\nselect 2, 2;\nselect 3;"
        );
        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
        assert_eq!(sql(&harness, tab, id).text, script);
    }

    #[test]
    fn an_answer_lands_where_the_edits_made_while_it_was_out_moved_its_statement() {
        let (mut harness, tab, id) = editor();
        let sent = sql_mut(&mut harness, tab, id);
        sent.text = "select 1;\nselect 3;".into();
        sent.cursor = 0;
        let asked = ask(&mut harness, tab, id, "the second one");
        // Typed above it, and after it, while the request is out.
        let typed = sql_mut(&mut harness, tab, id);
        typed.text.insert_str(0, "select 0;\n");
        typed.text.push_str("\nselect 4;");
        answered(&mut harness, asked, Ok(answer("select 2;", false)));
        assert_eq!(
            sql(&harness, tab, id).text,
            "select 0;\nselect 1;\n\n-- ✦ the second one\nselect 2;\nselect 3;\nselect 4;"
        );
        // Its statement edited or deleted while the request is out: after
        // the statement where the edits moved its place, never inside one.
        for (edited, with) in [
            (
                "\nselect 3;",
                "\nselect 3;\n\n-- ✦ the second one\nselect 2;",
            ),
            (
                "select 11;\nselect 3;",
                "select 11;\n\n-- ✦ the second one\nselect 2;\nselect 3;",
            ),
        ] {
            let (mut harness, tab, id) = editor();
            let sent = sql_mut(&mut harness, tab, id);
            sent.text = "select 1;\nselect 3;".into();
            sent.cursor = 0;
            let asked = ask(&mut harness, tab, id, "the second one");
            sql_mut(&mut harness, tab, id).text = edited.into();
            answered(&mut harness, asked, Ok(answer("select 2;", false)));
            assert_eq!(sql(&harness, tab, id).text, with, "{edited:?}");
        }
    }

    #[test]
    fn an_answer_lands_under_the_statement_the_field_opened_at() {
        let (mut harness, tab, id) = editor();
        let typed = sql_mut(&mut harness, tab, id);
        typed.text = "select 1;\nselect 3;".into();
        typed.cursor = 0;
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        // The caret goes to the second statement before Enter.
        let moved = sql_mut(&mut harness, tab, id);
        moved.cursor = moved.text.len();
        moved.ask.as_mut().unwrap().line = "the second one".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        answered(
            &mut harness,
            (session, request),
            Ok(answer("select 2;", false)),
        );
        assert_eq!(
            sql(&harness, tab, id).text,
            "select 1;\n\n-- ✦ the second one\nselect 2;\nselect 3;"
        );
    }

    #[test]
    fn the_field_s_gap_opens_under_the_line_its_answer_lands_after() {
        let (mut harness, tab, id) = editor();
        let typed = sql_mut(&mut harness, tab, id);
        typed.text = "select 1;\nselect 3;".into();
        typed.cursor = 0;
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let line = |harness: &Harness| {
            super::field_line(Some(tabletist_db::Dialect::Sqlite), sql(harness, tab, id))
        };
        assert_eq!(line(&harness), Some(1));
        // A line typed above it moves it down with its statement.
        sql_mut(&mut harness, tab, id)
            .text
            .insert_str(0, "select 0;\n");
        assert_eq!(line(&harness), Some(2));
        // Its statement deleted: where its answer would go, under the
        // statement found there.
        sql_mut(&mut harness, tab, id).text = "\nselect 3;".into();
        assert_eq!(line(&harness), Some(2));
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        assert_eq!(line(&harness), None);
        // A field that refines a block: under the block's last line.
        let (mut harness, tab, id) = editor();
        suggested_at(
            &mut harness,
            (tab, id),
            ("select 1;\nselect 3;", 0),
            "select 2\n  from t;",
        );
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        assert_eq!(line(&harness), Some(5));
    }

    #[test]
    fn a_refine_sent_again_takes_the_cursor_s_statement_as_it_is_then() {
        let (mut harness, tab, id) = editor();
        suggested_at(
            &mut harness,
            (tab, id),
            ("select 1;\nselect 3;", 0),
            "select 2;",
        );
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let failed = AskFailure::Ask(crate::assistant::ask::AskFailed::Declined);
        let sent = sql_mut(&mut harness, tab, id);
        sent.ask.as_mut().unwrap().phase = AskPhase::Failed(failed);
        // Sent again from the last statement.
        sent.cursor = sent.text.len();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let editor = sql(&harness, tab, id);
        let lands = editor.ask.as_ref().unwrap().lands.as_ref().unwrap();
        assert_eq!(lands.at, editor.text.len());
        // Failed again, its block typed over, the cursor on the first
        // statement: the field is under it before it is sent again.
        let failed = AskFailure::Ask(crate::assistant::ask::AskFailed::Declined);
        let typed = sql_mut(&mut harness, tab, id);
        typed.ask.as_mut().unwrap().phase = AskPhase::Failed(failed);
        typed.text.push_str("\nselect 4;");
        typed.suggestion = None;
        typed.cursor = 0;
        let line = super::field_line(Some(tabletist_db::Dialect::Sqlite), sql(&harness, tab, id));
        assert_eq!(line, Some(1));
    }

    #[test]
    fn an_answer_is_put_under_its_request_and_discard_takes_both_out() {
        let (mut harness, tab, id) = editor();
        let script = ("select 1;\nselect 3;", 0);
        suggested_at(&mut harness, (tab, id), script, "select 2;");
        let editor = sql(&harness, tab, id);
        let with = "select 1;\n\n-- ✦ the second one\nselect 2;\nselect 3;";
        assert_eq!(editor.text, with);
        // The block is the statement alone: the request is above it.
        let range = editor.suggested().unwrap().range.clone();
        assert_eq!(&editor.text[range], "select 2;");
        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
        assert_eq!(sql(&harness, tab, id).text, "select 1;\nselect 3;");
    }

    #[test]
    fn a_refine_writes_its_request_under_the_earlier_one() {
        let (mut harness, tab, id) = editor();
        let script = ("select 1;\nselect 3;", 0);
        suggested_at(&mut harness, (tab, id), script, "select 2;");
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        let refine = sql_mut(&mut harness, tab, id).ask.as_mut().unwrap();
        refine.line = "only even ones".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        let refined = Ok(answer("select 2, 2;", false));
        answered(&mut harness, (session, request), refined);
        assert_eq!(
            sql(&harness, tab, id).text,
            "select 1;\n\n-- ✦ the second one\n-- ✦ only even ones\nselect 2, 2;\nselect 3;"
        );
        // Discard takes the whole thread out with the block.
        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
        assert_eq!(sql(&harness, tab, id).text, "select 1;\nselect 3;");
    }

    #[test]
    fn a_refine_sent_unchanged_does_not_write_its_request_twice() {
        let (mut harness, tab, id) = editor();
        suggested_at(&mut harness, (tab, id), ("select 1;", 0), "select 2;");
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        let refined = Ok(answer("select 22;", false));
        answered(&mut harness, (session, request), refined);
        let with = "select 1;\n\n-- ✦ the second one\nselect 22;";
        assert_eq!(sql(&harness, tab, id).text, with);
    }

    #[test]
    fn ask_on_a_request_s_line_starts_from_that_request() {
        let (mut harness, tab, id) = editor();
        let editor = sql_mut(&mut harness, tab, id);
        editor.text = "-- ✦ images per kind\nselect 1;\n\nselect 2;".into();
        // Inside the mark, as text set from elsewhere may leave it.
        editor.cursor = 4;
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let editor = sql(&harness, tab, id);
        let ask = editor.ask.as_ref().unwrap();
        assert_eq!(ask.line, "images per kind");
        assert!(!ask.refines);
        // Its answer lands under the statement the line is over.
        let dialect = Some(tabletist_db::Dialect::Sqlite);
        assert_eq!(super::field_line(dialect, editor), Some(2));
    }

    #[test]
    fn ask_on_a_line_inside_a_string_is_no_request() {
        let text = "select '\n-- ✦ example\n';";
        let dialect = Some(tabletist_db::Dialect::Sqlite);
        assert_eq!(super::asked_at(dialect, text, 12), None);
        // Indented, it is one.
        let at = super::asked_at(dialect, "  -- ✦ example\nselect 1;", 5);
        assert_eq!(at, Some((0, "example".to_owned())));
    }

    #[test]
    fn ask_on_a_request_s_line_beside_a_suggested_block_asks_anew() {
        let (mut harness, tab, id) = editor();
        let script = "-- ✦ images per kind\nselect 1;";
        suggested_at(&mut harness, (tab, id), (script, script.len()), "select 2;");
        // On the earlier request's line: that request, a new ask.
        sql_mut(&mut harness, tab, id).cursor = 2;
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let ask = sql(&harness, tab, id).ask.clone().unwrap();
        assert_eq!((ask.line.as_str(), ask.refines), ("images per kind", false));
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        // On the block's own request's line: a refine of the block.
        let editor = sql_mut(&mut harness, tab, id);
        editor.cursor = editor.text.find("-- ✦ the second").unwrap();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let ask = sql(&harness, tab, id).ask.clone().unwrap();
        assert_eq!((ask.line.as_str(), ask.refines), ("the second one", true));
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        // Refine… on the card refines, wherever the cursor is.
        sql_mut(&mut harness, tab, id).cursor = 2;
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        assert!(sql(&harness, tab, id).ask.as_ref().unwrap().refines);
    }

    #[test]
    fn a_request_on_several_lines_is_written_on_one() {
        assert_eq!(super::asked_line("a\nb\r\n c"), "-- ✦ a b  c");
        let line = super::asked_in("  -- ✦ images per kind\n");
        assert_eq!(line, Some("images per kind"));
        assert_eq!(super::asked_in("-- images"), None);
        // Only what the editor marks as one.
        assert_eq!(super::asked_in("-- ✦images"), None);
    }

    #[test]
    fn a_refine_of_a_block_between_statements_puts_its_answer_in_the_blocks_place() {
        let (mut harness, tab, id) = editor();
        suggested_at(
            &mut harness,
            (tab, id),
            ("select 1;\nselect 3;", 0),
            "select 2;",
        );
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        answered(
            &mut harness,
            (session, request),
            Ok(answer("select 2, 2;", false)),
        );
        assert_eq!(
            sql(&harness, tab, id).text,
            "select 1;\n\n-- ✦ the second one\nselect 2, 2;\nselect 3;"
        );
        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
        assert_eq!(sql(&harness, tab, id).text, "select 1;\nselect 3;");
    }

    #[test]
    fn a_block_under_a_script_with_no_semicolon_is_a_statement_of_its_own() {
        for (script, with) in [
            ("select 1", "select 1\n;\n\n-- ✦ the second one\nselect 2;"),
            (
                "select 1 -- one\n",
                "select 1 -- one\n;\n\n-- ✦ the second one\nselect 2;",
            ),
            // A comment alone is no statement to end.
            ("-- notes", "-- notes\n\n-- ✦ the second one\nselect 2;"),
        ] {
            let (mut harness, tab, id) = editor();
            suggested(&mut harness, tab, id, script, "select 2;", false);
            assert_eq!(sql(&harness, tab, id).text, with);
            harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
            assert_eq!(sql(&harness, tab, id).text, script);
        }
        let (mut harness, tab, id) = editor();
        suggested(&mut harness, tab, id, "select 1", "select 2;", false);
        harness.app.apply(Action::AcceptAi {
            tab,
            sql_tab: id,
            run: false,
        });
        harness.app.apply(Action::RunSql {
            tab,
            sql_tab: id,
            all: true,
        });
        assert_eq!(
            runs(&harness),
            [["select 1", "-- ✦ the second one\nselect 2"]]
        );
    }

    #[test]
    fn discard_gives_back_the_script_byte_for_byte() {
        for script in ["", "select 1;\n", "select 1;", "select 1;\n\n"] {
            let (mut harness, tab, id) = editor();
            suggested(&mut harness, tab, id, script, "select 2;", false);
            let editor = sql(&harness, tab, id);
            assert!(editor.text.ends_with("select 2;"), "{script:?}");
            assert_ne!(editor.text, script);
            harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
            let editor = sql(&harness, tab, id);
            assert_eq!(editor.text, script);
            assert_eq!(editor.suggestion, None);
            assert_eq!(editor.go_to, Some(script.len()));
            // What the editor's undo history is handed is still the
            // script before the block went in.
            assert_eq!(editor.pending_block.as_deref(), Some(script));
        }
    }

    #[test]
    fn typing_in_the_script_accepts_the_block() {
        let (mut harness, tab, id) = editor();
        suggested(&mut harness, tab, id, "select 1;", "select 2;", false);
        sql_mut(&mut harness, tab, id).text.push_str(" -- mine now");
        harness.app.apply(Action::SqlTyped { tab, sql_tab: id });
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.suggestion, None);
        assert_eq!(
            editor.text,
            "select 1;\n\n-- ✦ the second one\nselect 2; -- mine now"
        );
        // Nothing is left to discard.
        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
        assert_eq!(
            sql(&harness, tab, id).text,
            "select 1;\n\n-- ✦ the second one\nselect 2; -- mine now"
        );
    }

    #[test]
    fn closing_the_field_while_it_waits_cancels_and_a_late_answer_changes_nothing() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select 1;".into();
        let (session, request) = ask(&mut harness, tab, id, "the second one");
        sql_mut(&mut harness, tab, id).focus_editor = false;
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        assert!(matches!(
            crate::testing::last_sent(&harness.app),
            Command::Cancel { session: on, request: stopped }
                if *on == session && *stopped == request
        ));
        assert_eq!(sql(&harness, tab, id).ask, None);
        assert!(sql(&harness, tab, id).focus_editor);

        // The answer was on its way already.
        answered(
            &mut harness,
            (session, request),
            Ok(answer("select 2;", false)),
        );
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, "select 1;");
        assert_eq!(editor.suggestion, None);
        assert_eq!(editor.ask, None);

        // Nor does it land in a field opened since, which did not ask it.
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        answered(
            &mut harness,
            (session, request),
            Ok(answer("select 2;", false)),
        );
        assert_eq!(sql(&harness, tab, id).text, "select 1;");
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::Typing));

        // A field closed while nothing is asked cancels nothing, and an
        // answer for a session that is gone is nobody's.
        let before = harness.app.backend.sent.len();
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        assert_eq!(harness.app.backend.sent.len(), before);
        answered(
            &mut harness,
            (SessionId(u64::MAX), request),
            Ok(answer("select 2;", false)),
        );
        assert_eq!(sql(&harness, tab, id).text, "select 1;");
    }

    #[test]
    fn no_key_in_the_keyring_shows_not_set_up() {
        let (mut harness, tab, id) = editor();
        let looks = |harness: &Harness| -> Vec<u64> {
            let sent = harness.app.backend.sent.iter();
            sent.filter_map(|command| match command {
                Command::Assistant(AssistantCommand::Look { asked, .. }) => Some(*asked),
                _ => None,
            })
            .collect()
        };
        // Nothing has looked for the key yet: the field does.
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let [look] = looks(&harness)[..] else {
            panic!("{} looks", looks(&harness).len());
        };
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::Typing));
        harness
            .app
            .apply(Action::Backend(Event::Assistant(AssistantEvent::Looked {
                asked: look,
                hint: Ok(None),
            })));
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::NotSetUp));
        // There is no line to send.
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "anything".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        assert!(asks(&harness).is_empty());

        // Opened again after that look, it says so at once, and does not
        // look again.
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::NotSetUp));
        assert_eq!(looks(&harness).len(), 1);
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });

        // A command is taken as set up, whatever a look says of it; the
        // backend's "no key" for a request sent says otherwise.
        harness.app.settings.ai_key_from = AiKeyFrom::Command;
        harness.app.settings.ai_key_command = vec!["pass".into(), "ai".into()];
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let look = *looks(&harness).last().unwrap();
        harness
            .app
            .apply(Action::Backend(Event::Assistant(AssistantEvent::Looked {
                asked: look,
                hint: Ok(None),
            })));
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::Typing));
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "anything".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, job) = *asks(&harness).last().unwrap();
        assert!(matches!(job.from, KeyFrom::Command(_)));
        answered(
            &mut harness,
            (session, request),
            Err(AskFailure::Key(TestFailed::NoKey)),
        );
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::NotSetUp));
    }

    /// Where the editor's request goes, as it is prepared on the fixture:
    /// the default model, SQLite's `main`, and no script, under what the
    /// window would work it out under now.
    fn prepared_for(harness: &Harness, tab: ConnTabId, id: TabId) -> crate::model::SentTo {
        let workspace = harness.app.workspace(tab).unwrap();
        let allowed = harness
            .app
            .ask_allowed(workspace, workspace.sql_tab(id).unwrap())
            .unwrap();
        assert_eq!(allowed.provider.model, crate::assistant::DEFAULT_MODEL);
        assert_eq!(allowed.session, workspace.session);
        crate::model::SentTo {
            model: crate::assistant::DEFAULT_MODEL.into(),
            home: "main".into(),
            script: None,
            allowed,
            saved_query: false,
        }
    }

    /// "What is sent?" of the editor's field, while it shows.
    fn sent_of(harness: &Harness, tab: ConnTabId, id: TabId) -> Option<&WhatIsSent> {
        sql(harness, tab, id).ask.as_ref()?.sent.as_ref()
    }

    /// The Previews sent, oldest first.
    fn previews(harness: &Harness) -> Vec<(SessionId, RequestId, &AskJob)> {
        let sent = harness.app.backend.sent.iter();
        sent.filter_map(|command| match command {
            Command::Preview {
                session,
                request,
                ask,
            } => Some((*session, *request, &**ask)),
            _ => None,
        })
        .collect()
    }

    /// The requests cancelled, oldest first.
    fn cancelled(harness: &Harness) -> Vec<RequestId> {
        let sent = harness.app.backend.sent.iter();
        sent.filter_map(|command| match command {
            Command::Cancel { request, .. } => Some(*request),
            _ => None,
        })
        .collect()
    }

    /// What the session would send: `payload` as the body.
    fn previewed(payload: &str) -> Previewed {
        Previewed {
            sent: Sent {
                names: 3,
                ..Sent::default()
            },
            payload: payload.into(),
        }
    }

    /// Opens the field with `line` in it, and asks what it would send:
    /// the request the Preview went as.
    fn show(harness: &mut Harness, tab: ConnTabId, id: TabId, line: &str) -> RequestId {
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        sql_mut(harness, tab, id).ask.as_mut().unwrap().line = line.into();
        harness
            .app
            .apply(Action::ShowWhatIsSent { tab, sql_tab: id });
        let (_, request, _) = *previews(harness).last().expect("a Preview was sent");
        request
    }

    fn came(harness: &mut Harness, request: RequestId, result: Result<Previewed, AskFailure>) {
        let session = harness
            .app
            .workspace(harness.app.active_tab_id())
            .unwrap()
            .session;
        harness.app.apply(Action::Backend(Event::Previewed {
            session,
            request,
            result,
        }));
    }

    #[test]
    fn what_is_sent_prepares_on_the_session_and_shows_what_came() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select * from users;".into();
        let session = harness.app.workspace(tab).unwrap().session;
        let request = show(&mut harness, tab, id, "the orders of each user");
        // The same job a request would go as, on the editor's session,
        // and nothing sent to the provider.
        let [(on, _, job)] = previews(&harness)[..] else {
            panic!("{} previews", previews(&harness).len());
        };
        assert_eq!(on, session);
        assert_eq!(job.text, "the orders of each user");
        assert_eq!(job.script, "select * from users;");
        let main = |name: &str| ObjectRef::new("main", name);
        assert_eq!(
            job.tables,
            [
                (main("orders"), ObjectKind::Table),
                (main("users"), ObjectKind::Table)
            ]
        );
        assert!(asks(&harness).is_empty());
        // Its one line of script.
        let to = crate::model::SentTo {
            script: Some(1),
            ..prepared_for(&harness, tab, id)
        };
        assert_eq!(
            sent_of(&harness, tab, id),
            Some(&WhatIsSent::Reading {
                request,
                to: to.clone()
            })
        );
        // The field still waits for its line: nothing was asked.
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::Typing));

        came(&mut harness, request, Ok(previewed("{\"model\": \"m\"}")));
        assert_eq!(
            sent_of(&harness, tab, id),
            Some(&WhatIsSent::Shown {
                previewed: previewed("{\"model\": \"m\"}"),
                to: to.clone()
            })
        );
        // What failed is said in its place.
        let again = show(&mut harness, tab, id, "the orders of each user");
        came(
            &mut harness,
            again,
            Err(AskFailure::Schema("no such table: secret_plans".into())),
        );
        let failed = sent_of(&harness, tab, id).unwrap();
        assert!(matches!(failed, WhatIsSent::Failed(AskFailure::Schema(_))));
        // Neither prints the request, the body or what the database said.
        let printed = format!("{:?}", sql(&harness, tab, id).ask);
        assert!(!printed.contains("orders"), "{printed}");
        assert!(!printed.contains("secret_plans"), "{printed}");
        assert_eq!(
            format!(
                "{:?}",
                WhatIsSent::Shown {
                    previewed: previewed("{\"secret\": 1}"),
                    to: prepared_for(&harness, tab, id)
                }
            ),
            "Shown"
        );
    }

    #[test]
    fn an_empty_line_previews_and_no_key_is_needed() {
        let (mut harness, tab, id) = editor();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let look = harness
            .app
            .backend
            .sent
            .iter()
            .find_map(|command| match command {
                Command::Assistant(AssistantCommand::Look { asked, .. }) => Some(*asked),
                _ => None,
            })
            .expect("the field looked for the key");
        harness
            .app
            .apply(Action::Backend(Event::Assistant(AssistantEvent::Looked {
                asked: look,
                hint: Ok(None),
            })));
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::NotSetUp));
        // The script and the schema go with an empty line all the same.
        harness
            .app
            .apply(Action::ShowWhatIsSent { tab, sql_tab: id });
        let [(_, request, job)] = previews(&harness)[..] else {
            panic!("{} previews", previews(&harness).len());
        };
        assert_eq!(job.text, "");
        assert_eq!(
            sent_of(&harness, tab, id),
            Some(&WhatIsSent::Reading {
                request,
                to: prepared_for(&harness, tab, id)
            })
        );
    }

    #[test]
    fn what_is_sent_is_refused_where_the_administrators_rules_cannot_be_read() {
        let (mut harness, tab, id) = editor();
        harness.app.managed = Managed::Unreadable {
            path: "/etc/tabletist/managed.toml".into(),
            problem: "line 3 is no rule".into(),
        };
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "the orders".into();
        harness
            .app
            .apply(Action::ShowWhatIsSent { tab, sql_tab: id });
        assert!(previews(&harness).is_empty());
        let refused = Refusal::PolicyNeedsFixing.to_string();
        assert_eq!(
            sent_of(&harness, tab, id),
            Some(&WhatIsSent::Failed(AskFailure::Refused(refused)))
        );
        // The field itself is untouched.
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::Typing));
    }

    #[test]
    fn copy_full_payload_copies_the_body_and_says_so() {
        let (mut harness, tab, id) = editor();
        // Nothing shows yet: nothing is copied.
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        harness
            .app
            .apply(Action::CopyAskPayload { tab, sql_tab: id });
        assert_eq!(harness.app.to_clipboard, None);
        assert_eq!(harness.app.said, None);
        // Nor while the session works it out.
        let request = show(&mut harness, tab, id, "the orders of each user");
        harness
            .app
            .apply(Action::CopyAskPayload { tab, sql_tab: id });
        assert_eq!(harness.app.to_clipboard, None);

        let body = "{\n  \"model\": \"m\",\n  \"messages\": []\n}";
        came(&mut harness, request, Ok(previewed(body)));
        harness
            .app
            .apply(Action::CopyAskPayload { tab, sql_tab: id });
        assert_eq!(harness.app.to_clipboard.as_deref(), Some(body));
        assert_eq!(harness.app.said.as_deref(), Some("Copied the request"));
        // It stays shown.
        assert!(matches!(
            sent_of(&harness, tab, id),
            Some(WhatIsSent::Shown { .. })
        ));
    }

    #[test]
    fn what_is_sent_counts_the_script_as_it_was_prepared() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select 1;\nselect 2;\nselect 3;".into();
        let request = show(&mut harness, tab, id, "the orders");
        // Formatted while the session reads: what Copy gives is the
        // script as it went.
        sql_mut(&mut harness, tab, id).text = "select 1; select 2; select 3;".into();
        came(&mut harness, request, Ok(previewed("{}")));
        let Some(WhatIsSent::Shown { to, .. }) = sent_of(&harness, tab, id) else {
            panic!("not shown");
        };
        assert_eq!(to.script, Some(3));
    }

    #[test]
    fn closing_the_tab_cancels_the_what_is_sent_it_reads() {
        let (mut harness, tab, id) = editor();
        let request = show(&mut harness, tab, id, "the orders");
        harness.app.apply(Action::CloseTab { tab, id });
        assert!(cancelled(&harness).contains(&request));
    }

    #[test]
    fn a_new_session_closes_the_what_is_sent_the_old_one_read() {
        let (mut harness, tab, id) = editor();
        let _ = show(&mut harness, tab, id, "the orders");
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.forget_session_requests();
        assert_eq!(sent_of(&harness, tab, id), None);
    }

    #[test]
    fn switching_the_database_closes_the_what_is_sent_shown() {
        let (mut harness, tab, id) = editor();
        let request = show(&mut harness, tab, id, "the orders");
        came(&mut harness, request, Ok(previewed("{}")));
        assert!(matches!(
            sent_of(&harness, tab, id),
            Some(WhatIsSent::Shown { .. })
        ));
        harness.app.apply(Action::SwitchDatabase {
            tab,
            database: "other".into(),
        });
        // What it showed, and what Copy full payload would copy, was the
        // other database's.
        assert_eq!(sent_of(&harness, tab, id), None);
    }

    #[test]
    fn a_cancelled_preview_closes_what_is_sent_quietly() {
        let (mut harness, tab, id) = editor();
        let request = show(&mut harness, tab, id, "the orders");
        came(&mut harness, request, Err(AskFailure::Cancelled));
        // Nothing to say of it: closed, as a cancelled request is.
        assert_eq!(sent_of(&harness, tab, id), None);
        assert_eq!(phase(&harness, tab, id), Some(&AskPhase::Typing));
    }

    #[test]
    fn what_is_sent_waits_while_the_request_is_out() {
        let (mut harness, tab, id) = editor();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "the orders".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        assert!(matches!(
            phase(&harness, tab, id),
            Some(AskPhase::Waiting { .. })
        ));
        // No Preview is queued behind it, for nobody to cancel.
        harness
            .app
            .apply(Action::ShowWhatIsSent { tab, sql_tab: id });
        assert!(previews(&harness).is_empty());
        assert_eq!(sent_of(&harness, tab, id), None);
    }

    #[test]
    fn a_request_refused_for_the_rules_closes_what_is_sent() {
        let (mut harness, tab, id) = editor();
        let request = show(&mut harness, tab, id, "the orders");
        came(&mut harness, request, Ok(previewed("{}")));
        assert!(matches!(
            sent_of(&harness, tab, id),
            Some(WhatIsSent::Shown { .. })
        ));
        harness.app.managed = Managed::Unreadable {
            path: "/etc/tabletist/managed.toml".into(),
            problem: "line 3 is no rule".into(),
        };
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        assert!(asks(&harness).is_empty());
        assert!(matches!(
            phase(&harness, tab, id),
            Some(AskPhase::Failed(AskFailure::Refused(_)))
        ));
        // No body stays shown beside the refusal.
        assert_eq!(sent_of(&harness, tab, id), None);
    }

    #[test]
    fn a_preview_the_field_no_longer_reads_is_dropped() {
        let (mut harness, tab, id) = editor();
        let first = show(&mut harness, tab, id, "the orders");
        // Asked for again: the first is cancelled, and its answer dropped.
        let second = show(&mut harness, tab, id, "the orders");
        assert_ne!(first, second);
        assert_eq!(cancelled(&harness), [first]);
        came(&mut harness, first, Ok(previewed("first")));
        assert_eq!(
            sent_of(&harness, tab, id),
            Some(&WhatIsSent::Reading {
                request: second,
                to: prepared_for(&harness, tab, id)
            })
        );
        // Nor does another request's answer land.
        came(&mut harness, RequestId(9_999), Ok(previewed("other")));
        assert_eq!(
            sent_of(&harness, tab, id),
            Some(&WhatIsSent::Reading {
                request: second,
                to: prepared_for(&harness, tab, id)
            })
        );
        came(&mut harness, second, Ok(previewed("second")));
        assert_eq!(
            sent_of(&harness, tab, id),
            Some(&WhatIsSent::Shown {
                previewed: previewed("second"),
                to: prepared_for(&harness, tab, id)
            })
        );
        // A late answer of the first one again changes nothing.
        came(&mut harness, first, Ok(previewed("first")));
        assert_eq!(
            sent_of(&harness, tab, id),
            Some(&WhatIsSent::Shown {
                previewed: previewed("second"),
                to: prepared_for(&harness, tab, id)
            })
        );
    }

    #[test]
    fn closing_it_closing_the_field_or_sending_the_request_drops_it() {
        let (mut harness, tab, id) = editor();
        // Closed while the session works it out: cancelled, and its
        // answer goes nowhere.
        let request = show(&mut harness, tab, id, "the orders");
        harness
            .app
            .apply(Action::CloseWhatIsSent { tab, sql_tab: id });
        assert_eq!(sent_of(&harness, tab, id), None);
        assert_eq!(cancelled(&harness), [request]);
        came(&mut harness, request, Ok(previewed("late")));
        assert_eq!(sent_of(&harness, tab, id), None);

        // Closed once shown: nothing to cancel.
        let request = show(&mut harness, tab, id, "the orders");
        came(&mut harness, request, Ok(previewed("body")));
        harness
            .app
            .apply(Action::CloseWhatIsSent { tab, sql_tab: id });
        assert_eq!(sent_of(&harness, tab, id), None);
        assert_eq!(cancelled(&harness).len(), 1);

        // The field closed with it.
        let request = show(&mut harness, tab, id, "the orders");
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        assert_eq!(cancelled(&harness).last(), Some(&request));
        came(&mut harness, request, Ok(previewed("late")));
        assert_eq!(sql(&harness, tab, id).ask, None);
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        assert_eq!(sent_of(&harness, tab, id), None);

        // The request sent: what it sends is what it sent.
        let request = show(&mut harness, tab, id, "the orders");
        came(&mut harness, request, Ok(previewed("body")));
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        assert_eq!(asks(&harness).len(), 1);
        assert_eq!(sent_of(&harness, tab, id), None);
    }

    /// A SQL editor on the fixture connection whose schema lists
    /// `active_users`, `orders` and `users`, with the assistant on.
    fn listing_editor() -> (Harness, ConnTabId, TabId) {
        let mut harness = Harness::new();
        let tab = harness.connect_with(fixture_connection(), fixture_objects());
        let id = editor_on(&mut harness, tab);
        (harness, tab, id)
    }

    fn add(harness: &mut Harness, tab: ConnTabId, id: TabId, name: &str) {
        let table = ObjectRef::new("main", name);
        harness.app.apply(Action::AddAskTable {
            tab,
            sql_tab: id,
            table,
        });
    }

    #[test]
    fn an_added_table_goes_first_and_stays_until_the_field_closes() {
        let (mut harness, tab, id) = listing_editor();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        add(&mut harness, tab, id, "users");
        let main = |name: &str| ObjectRef::new("main", name);
        let asked = ask(&mut harness, tab, id, "the orders");
        let tables = |harness: &Harness| asks(harness).last().unwrap().2.tables.clone();
        assert_eq!(
            tables(&harness),
            [
                (main("users"), ObjectKind::Table),
                (main("orders"), ObjectKind::Table)
            ]
        );
        // An answer with no statement leaves the field, and the table
        // goes with its next request too.
        let mut words = answer("", false);
        words.answer.says = "Which orders?".into();
        answered(&mut harness, asked, Ok(words));
        ask(&mut harness, tab, id, "the orders of last week");
        assert_eq!(tables(&harness)[0].0, main("users"));
        // Added twice, it goes once.
        add(&mut harness, tab, id, "users");
        let added = &sql(&harness, tab, id).ask.as_ref().unwrap().added;
        assert_eq!(added, &[main("users")]);
        // A new field starts with none.
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        assert!(
            sql(&harness, tab, id)
                .ask
                .as_ref()
                .unwrap()
                .added
                .is_empty()
        );
    }

    #[test]
    fn the_limit_of_tables_never_drops_an_added_one() {
        let known: Vec<(ObjectRef, ObjectKind)> = (0..30)
            .map(|at| (ObjectRef::new("main", format!("t{at}")), ObjectKind::Table))
            .collect();
        let listed = super::Listed {
            home: "main".into(),
            known,
        };
        let line: Vec<String> = (0..25).map(|at| format!("t{at}")).collect();
        let added = [ObjectRef::new("main", "t29")];
        let chosen = listed.chosen(
            &added,
            &line.join(" "),
            "",
            &tabletist_db::agent::Sources::default(),
        );
        assert_eq!(chosen.len(), crate::assistant::context::MAX_TABLES);
        assert_eq!(chosen[0].0.name, "t29");
        assert_eq!(chosen[1].0.name, "t0");
        // A table the tree no longer lists is left out.
        let gone = [ObjectRef::new("main", "dropped")];
        let chosen = listed.chosen(&gone, "t1", "", &tabletist_db::agent::Sources::default());
        assert_eq!(chosen.len(), 1);
    }

    #[test]
    fn plus_table_s_list_opens_and_an_add_closes_it_and_reads_what_is_sent_again() {
        let (mut harness, tab, id) = listing_editor();
        let request = show(&mut harness, tab, id, "the orders");
        came(&mut harness, request, Ok(previewed("{}")));
        harness.app.apply(Action::PickAskTable {
            tab,
            sql_tab: id,
            open: true,
        });
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(ask.picking.as_ref().is_some_and(|picking| picking.focus));
        assert!(!ask.focus);
        let before = previews(&harness).len();
        add(&mut harness, tab, id, "users");
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(ask.picking.is_none());
        assert!(ask.focus, "the keyboard goes back to the line");
        // "What is sent?" is read again, with the table.
        let previews = previews(&harness);
        assert_eq!(previews.len(), before + 1);
        assert_eq!(previews.last().unwrap().2.tables[0].0.name, "users");
        assert!(matches!(
            sent_of(&harness, tab, id),
            Some(WhatIsSent::Reading { .. })
        ));
        // Closed without a table, the list gives the keyboard back.
        harness.app.apply(Action::PickAskTable {
            tab,
            sql_tab: id,
            open: true,
        });
        harness.app.apply(Action::PickAskTable {
            tab,
            sql_tab: id,
            open: false,
        });
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(ask.picking.is_none() && ask.focus);
        // Taken out again.
        harness.app.apply(Action::RemoveAskTable {
            tab,
            sql_tab: id,
            table: ObjectRef::new("main", "users"),
        });
        assert!(
            sql(&harness, tab, id)
                .ask
                .as_ref()
                .unwrap()
                .added
                .is_empty()
        );
    }

    #[test]
    fn no_table_is_added_while_the_request_is_out() {
        let (mut harness, tab, id) = listing_editor();
        ask(&mut harness, tab, id, "the orders");
        add(&mut harness, tab, id, "users");
        let field = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(field.added.is_empty());
        // Nor is the list opened then.
        harness.app.apply(Action::PickAskTable {
            tab,
            sql_tab: id,
            open: true,
        });
        let field = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert_eq!(field.picking, None);
        assert!(field.focus);
    }

    #[test]
    fn a_database_switch_takes_the_added_tables_out() {
        let (mut harness, tab, id) = listing_editor();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        add(&mut harness, tab, id, "users");
        harness.app.apply(Action::PickAskTable {
            tab,
            sql_tab: id,
            open: true,
        });
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .forget_session_requests();
        let field = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(field.added.is_empty());
        assert_eq!(field.picking, None);
        assert!(field.focus);
    }

    #[test]
    fn refine_opens_the_field_with_the_last_request_and_the_answer_replaces_the_block() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select 1".into();
        let asked = ask(&mut harness, tab, id, "the second one");
        answered(&mut harness, asked, Ok(answer("SELECT 2;", false)));
        let with_block = sql(&harness, tab, id).text.clone();
        assert_eq!(with_block, "select 1\n;\n\n-- ✦ the second one\nSELECT 2;");
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        let ask_now = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(ask_now.refines);
        assert_eq!(ask_now.line, "the second one");
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "the second one, twice".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, job) = *asks(&harness).last().unwrap();
        // The block goes with the script, as context.
        assert_eq!(job.script, with_block);
        answered(
            &mut harness,
            (session, request),
            Ok(answer("SELECT 2, 2;", false)),
        );
        let editor = sql(&harness, tab, id);
        // In the block's place, with the same newlines before it.
        assert_eq!(
            editor.text,
            "select 1\n;\n\n-- ✦ the second one\n-- ✦ the second one, twice\nSELECT 2, 2;"
        );
        assert_eq!(editor.ask, None);
        let block = editor.suggested().expect("the answer is suggested");
        assert_eq!(&editor.text[block.range.clone()], "SELECT 2, 2;");
        assert_eq!(block.asked, "the second one, twice");
        // Discarding it gives back the script as it was before either.
        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
        assert_eq!(sql(&harness, tab, id).text, "select 1");
    }

    #[test]
    fn a_refine_sends_the_tables_its_block_s_request_added() {
        let (mut harness, tab, id) = listing_editor();
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        add(&mut harness, tab, id, "users");
        let asked = ask(&mut harness, tab, id, "the orders");
        answered(&mut harness, asked, Ok(answer("SELECT 2;", false)));
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        let users = ObjectRef::new("main", "users");
        let added = &sql(&harness, tab, id).ask.as_ref().unwrap().added;
        assert_eq!(added, std::slice::from_ref(&users));
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let tables = asks(&harness).last().unwrap().2.tables.clone();
        assert_eq!(tables.first(), Some(&(users, ObjectKind::Table)));
    }

    #[test]
    fn a_refine_whose_block_was_typed_over_puts_its_answer_under_the_script() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select 1;".into();
        let asked = ask(&mut harness, tab, id, "the second one");
        answered(&mut harness, asked, Ok(answer("SELECT 2;", false)));
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        // Typed in while the request is out: the block is the person's.
        sql_mut(&mut harness, tab, id).text.push_str(" -- mine");
        answered(
            &mut harness,
            (session, request),
            Ok(answer("SELECT 3;", false)),
        );
        assert_eq!(
            sql(&harness, tab, id).text,
            "select 1;\n\n-- ✦ the second one\nSELECT 2; -- mine\n\n-- ✦ the second one\nSELECT 3;"
        );
    }

    #[test]
    fn a_refine_that_brings_no_statement_leaves_the_block() {
        let (mut harness, tab, id) = editor();
        sql_mut(&mut harness, tab, id).text = "select 1;".into();
        let asked = ask(&mut harness, tab, id, "the second one");
        answered(&mut harness, asked, Ok(answer("SELECT 2;", false)));
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        let mut words = answer("", false);
        words.answer.says = "It does that already.".into();
        answered(&mut harness, (session, request), Ok(words));
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, "select 1;\n\n-- ✦ the second one\nSELECT 2;");
        assert!(editor.suggested().is_some());
        assert!(matches!(
            editor.ask.as_ref().map(|ask| &ask.phase),
            Some(AskPhase::Said(_))
        ));
    }
}
