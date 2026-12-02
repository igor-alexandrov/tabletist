//! What an agent's read may hold on Oracle, beyond what every dialect
//! refuses ([`super::check_read`]). Oracle's read-only fence is weaker than
//! the other engines': a function the users wrote may run an autonomous
//! transaction, which `SET TRANSACTION READ ONLY` does not stop, and the
//! supplied packages reach files, sockets, mail and other sessions. So the
//! check here refuses the packages by name, database links, inline PL/SQL,
//! and sequences' `NEXTVAL`, in both readings of the text.

use sqlparser::tokenizer::Token;

use super::{Param, Piece, Read, Refusal};
use crate::Dialect;
use crate::sql::{self, TokenKind};

/// Refuses a database link, `@name` after a table or a function, in either
/// reading of the text. A link runs the read on another database, with
/// the link's own user, and that one's rules are not known here. An `@` in
/// a string, a comment or a quoted name is not one.
pub(super) fn links(tokens: &[Token], text: &str) -> Result<(), Refusal> {
    let parsed = tokens.iter().any(|token| match token {
        Token::AtSign => true,
        Token::Word(word) => word.quote_style.is_none() && word.value.contains('@'),
        Token::Placeholder(written) => written.starts_with('@'),
        _ => false,
    });
    let own = sql::tokenize(crate::Dialect::Oracle, text)
        .iter()
        .any(|token| match token.kind {
            TokenKind::Keyword
            | TokenKind::Identifier
            | TokenKind::Operator
            | TokenKind::Punctuation => text[token.range.clone()].contains('@'),
            TokenKind::Whitespace
            | TokenKind::Comment
            | TokenKind::ExecutableComment
            | TokenKind::String
            | TokenKind::Number
            | TokenKind::QuotedIdentifier
            | TokenKind::Semicolon => false,
        });
    if parsed || own {
        return Err(Refusal::NotAllowed("A database link (@name)".into()));
    }
    Ok(())
}

/// The packages whose names start so are never called: `DBMS_LOCK`,
/// `DBMS_SCHEDULER`, `DBMS_PIPE`, `DBMS_XMLGEN`, `DBMS_JAVA`, `DBMS_SQL`,
/// `DBMS_LOB`'s file calls, `UTL_HTTP`, `UTL_FILE`, `UTL_TCP`, `UTL_SMTP`,
/// `UTL_INADDR` and the rest. Refused as a word anywhere, and not as a call
/// only: `dbms_random.value` is called with no parenthesis, and
/// `sys.dbms_lock.sleep(1)` has the package a name before the call's.
const PACKAGE_PREFIXES: [&str; 2] = ["dbms_", "utl_"];

/// Refuses what the word at `index` of `pieces` makes of a read on Oracle.
pub(super) fn word_read(pieces: &[Piece], index: usize) -> Result<(), Refusal> {
    let Some(Piece::Word { text, quoted }) = pieces.get(index) else {
        return Ok(());
    };
    let lower = text.to_ascii_lowercase();
    if PACKAGE_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return Err(Refusal::FunctionNotAllowed(text.clone()));
    }
    if *quoted {
        return match pieces.get(index + 1) {
            Some(Piece::Open) => call_read(pieces, index, text, &lower),
            _ => Ok(()),
        };
    }
    let next = match pieces.get(index + 1) {
        Some(Piece::Word {
            text,
            quoted: false,
        }) => Some(text.to_ascii_lowercase()),
        _ => None,
    };
    if matches!(pieces.get(index + 1), Some(Piece::Open)) {
        call_read(pieces, index, text, &lower)?;
    }
    match (lower.as_str(), next.as_deref()) {
        // Inline PL/SQL, 12c: `WITH FUNCTION f … SELECT`.
        ("with", Some("function" | "procedure")) => {
            Err(Refusal::NotAllowed("WITH FUNCTION (inline PL/SQL)".into()))
        }
        // It moves the sequence for good, in a transaction of its own.
        ("nextval", _) => Err(Refusal::NotAllowed("A sequence's NEXTVAL".into())),
        _ => Ok(()),
    }
}

/// Refuses the name before a `(` unless it is an Oracle function or a word
/// of the grammar. Oracle resolves a name a user wrote like a built-in one,
/// and the text cannot tell them apart, so only the names Oracle's own SQL
/// has are called: a package's function (`pkg.f(`), a schema's (`s.f(`), a
/// quoted name and anything not in [`BUILTINS`] is refused. `col(+)` is
/// an outer join, and `name (a, b) AS (` is a common table expression's
/// column list.
///
/// What this cannot see: a function of the users' called with no
/// parenthesis (`SELECT my_function FROM dual`, `pkg.f`), which Oracle reads
/// as a call and the text as a column. A database user that may only read
/// is the fence for that (the plan's risk 4).
fn call_read(pieces: &[Piece], index: usize, text: &str, lower: &str) -> Result<(), Refusal> {
    let refuse = || Refusal::FunctionNotAllowed(qualified(pieces, index, text));
    let quoted = matches!(pieces.get(index), Some(Piece::Word { quoted: true, .. }));
    // `d.id(+)`.
    if matches!(
        (pieces.get(index + 2), pieces.get(index + 3)),
        (Some(Piece::Plus), Some(Piece::Close))
    ) {
        return Ok(());
    }
    if index > 0 && matches!(pieces.get(index - 1), Some(Piece::Dot)) {
        return Err(refuse());
    }
    if starts_a_cte(pieces, index) {
        return Ok(());
    }
    if quoted {
        return Err(refuse());
    }
    match GRAMMAR.contains(&lower) || BUILTINS.contains(&lower) {
        true => Ok(()),
        false => Err(refuse()),
    }
}

/// `pkg.f` for a name written with its qualifiers, as the agent wrote it.
fn qualified(pieces: &[Piece], index: usize, text: &str) -> String {
    let mut name = text.to_owned();
    let mut at = index;
    while at >= 2 && matches!(pieces.get(at - 1), Some(Piece::Dot)) {
        let Some(Piece::Word { text, .. }) = pieces.get(at - 2) else {
            break;
        };
        name = format!("{text}.{name}");
        at -= 2;
    }
    name
}

/// Names the shape of an Oracle statement the parser fails on, and says
/// what to write instead, so that an honest read is not refused without a
/// word. `words` are the statement's, in capitals. `None` for a statement
/// that is not one of the known shapes: it is not read, and says only that.
pub(super) fn unread(dialect: Dialect, words: &[String]) -> Option<Refusal> {
    match dialect {
        Dialect::Oracle => {}
        Dialect::Postgres
        | Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb => return None,
    }
    let at = |index: usize| words.get(index).map(String::as_str);
    let shape = |what, instead| Some(Refusal::Unsupported { what, instead });
    if at(0) == Some("EXPLAIN") {
        return Some(Refusal::NotAllowed("EXPLAIN PLAN".into()));
    }
    for index in 0..words.len() {
        let found = match (at(index), at(index + 1)) {
            (Some("KEEP"), Some("DENSE_RANK")) | (Some("KEEP"), _) => shape(
                "KEEP (DENSE_RANK …)",
                "Use FIRST_VALUE or LAST_VALUE over a window, or ROW_NUMBER() in a subquery.",
            ),
            (Some("SIBLINGS"), _) => shape(
                "ORDER SIBLINGS BY",
                "Select LEVEL and order by the path from SYS_CONNECT_BY_PATH, or order the \
                 result without SIBLINGS.",
            ),
            (Some("AS"), Some("OF")) | (Some("VERSIONS"), Some("BETWEEN")) => shape(
                "a flashback query (AS OF, VERSIONS BETWEEN)",
                "Query the current data.",
            ),
            (
                Some("MODEL"),
                Some(
                    "DIMENSION" | "PARTITION" | "RETURN" | "REFERENCE" | "MAIN" | "IGNORE"
                    | "UNIQUE",
                ),
            ) => shape(
                "the MODEL clause",
                "Compute it with analytic functions or a recursive WITH.",
            ),
            (Some("PIVOT"), Some("XML")) => shape(
                "PIVOT XML",
                "Use PIVOT with a list of values, or aggregate with CASE.",
            ),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Whether the name at `index` begins `name (a, b, c) AS (`, a common table
/// expression with its column list, which Oracle needs for a recursive one.
fn starts_a_cte(pieces: &[Piece], index: usize) -> bool {
    let mut at = index + 2;
    loop {
        if !matches!(pieces.get(at), Some(Piece::Word { .. })) {
            return false;
        }
        at += 1;
        match pieces.get(at) {
            Some(Piece::Comma) => at += 1,
            _ => break,
        }
    }
    matches!(
        (pieces.get(at), pieces.get(at + 1), pieces.get(at + 2)),
        (
            Some(Piece::Close),
            Some(Piece::Word { text, quoted: false }),
            Some(Piece::Open)
        ) if text.eq_ignore_ascii_case("as")
    )
}

/// Words of the grammar and of the types that stand before a `(` and are
/// not calls: `IN (`, `EXISTS (`, `OVER (`, `NUMBER(10)`, `INTERVAL '1' DAY(3)`.
const GRAMMAR: &[&str] = &[
    "all",
    "and",
    "any",
    "as",
    "between",
    "by",
    "case",
    "char",
    "cluster",
    "columns",
    "connect_by_root",
    "cube",
    "cycle",
    "date",
    "day",
    "dec",
    "decimal",
    "distinct",
    "else",
    "escape",
    "exists",
    "float",
    "from",
    "group",
    "grouping",
    "having",
    "hour",
    "in",
    "intersect",
    "interval",
    "is",
    "keep",
    "measures",
    "rules",
    "xml",
    "join",
    "lateral",
    "like",
    "minus",
    "minute",
    "month",
    "nchar",
    "not",
    "nulls",
    "number",
    "numeric",
    "nvarchar2",
    "of",
    "on",
    "or",
    "order",
    "over",
    "partition",
    "path",
    "pivot",
    "prior",
    "raw",
    "rollup",
    "row",
    "sample",
    "search",
    "second",
    "seed",
    "select",
    "set",
    "some",
    "start",
    "table",
    "then",
    "timestamp",
    "union",
    "unique",
    "unpivot",
    "urowid",
    "using",
    "values",
    "varchar",
    "varchar2",
    "when",
    "where",
    "with",
    "year",
];

/// Oracle's own SQL functions: those of the SQL Language Reference that read
/// and compute, and none that reach out of the database or run other SQL.
/// What is left out on purpose: `SYS_CONTEXT`, `XMLTYPE`, `XMLQUERY`,
/// `XMLTABLE`, `EXTRACTVALUE`, `HTTPURITYPE` and the other URI types,
/// `BFILENAME`, `SYS_DBURIGEN`, `SYS_XMLGEN`, `DEREF`, `ORA_*` and the data
/// mining functions.
const BUILTINS: &[&str] = &[
    "abs",
    "acos",
    "add_months",
    "any_value",
    "approx_count_distinct",
    "approx_median",
    "approx_percentile",
    "approx_percentile_agg",
    "approx_rank",
    "approx_sum",
    "ascii",
    "asciistr",
    "asin",
    "atan",
    "atan2",
    "avg",
    "bin_to_num",
    "bitand",
    "cardinality",
    "cast",
    "ceil",
    "chartorowid",
    "chr",
    "coalesce",
    "collect",
    "compose",
    "concat",
    "contains",
    "convert",
    "corr",
    "cos",
    "cosh",
    "count",
    "covar_pop",
    "covar_samp",
    "cume_dist",
    "current_date",
    "current_timestamp",
    "decode",
    "decompose",
    "dense_rank",
    "dump",
    "empty_blob",
    "empty_clob",
    "exp",
    "extract",
    "first",
    "first_value",
    "floor",
    "from_tz",
    "greatest",
    "group_id",
    "grouping_id",
    "hextoraw",
    "initcap",
    "instr",
    "instr2",
    "instr4",
    "instrb",
    "instrc",
    "is_json",
    "json_array",
    "json_arrayagg",
    "json_dataguide",
    "json_exists",
    "json_mergepatch",
    "json_object",
    "json_objectagg",
    "json_query",
    "json_scalar",
    "json_serialize",
    "json_table",
    "json_transform",
    "json_value",
    "lag",
    "last",
    "last_day",
    "last_value",
    "lead",
    "least",
    "length",
    "length2",
    "length4",
    "lengthb",
    "lengthc",
    "listagg",
    "ln",
    "lnnvl",
    "localtimestamp",
    "log",
    "lower",
    "lpad",
    "ltrim",
    "max",
    "median",
    "min",
    "mod",
    "months_between",
    "multiset",
    "nanvl",
    "nchr",
    "new_time",
    "next_day",
    "nls_charset_id",
    "nls_charset_name",
    "nls_initcap",
    "nls_lower",
    "nls_upper",
    "nlssort",
    "nth_value",
    "ntile",
    "nullif",
    "numtodsinterval",
    "numtoyminterval",
    "nvl",
    "nvl2",
    "percent_rank",
    "percentile_cont",
    "percentile_disc",
    "power",
    "rank",
    "ratio_to_report",
    "rawtohex",
    "rawtonhex",
    "regexp_count",
    "regexp_instr",
    "regexp_like",
    "regexp_replace",
    "regexp_substr",
    "regr_avgx",
    "regr_avgy",
    "regr_count",
    "regr_intercept",
    "regr_r2",
    "regr_slope",
    "regr_sxx",
    "regr_sxy",
    "regr_syy",
    "remainder",
    "replace",
    "round",
    "row_number",
    "rowidtochar",
    "rpad",
    "rtrim",
    "score",
    "sign",
    "sin",
    "sinh",
    "soundex",
    "sqrt",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "substr",
    "substr2",
    "substr4",
    "substrb",
    "substrc",
    "sum",
    "sys_connect_by_path",
    "sys_extract_utc",
    "sys_guid",
    "tan",
    "tanh",
    "to_binary_double",
    "to_binary_float",
    "to_blob",
    "to_char",
    "to_clob",
    "to_date",
    "to_dsinterval",
    "to_lob",
    "to_multi_byte",
    "to_nchar",
    "to_nclob",
    "to_number",
    "to_single_byte",
    "to_timestamp",
    "to_timestamp_tz",
    "to_yminterval",
    "translate",
    "treat",
    "trim",
    "trunc",
    "tz_offset",
    "unistr",
    "upper",
    "userenv",
    "validate_conversion",
    "var_pop",
    "var_samp",
    "variance",
    "vsize",
    "width_bucket",
    "xmlagg",
    "xmlattributes",
    "xmlcast",
    "xmlcdata",
    "xmlcolattval",
    "xmlcomment",
    "xmlconcat",
    "xmlelement",
    "xmlforest",
    "xmlparse",
    "xmlpi",
    "xmlroot",
    "xmlserialize",
];

/// A value an agent sent, as Oracle's driver binds it to a placeholder.
/// It leaves out what the values are in its `Debug` output, as [`Param`]
/// does.
#[derive(Clone, PartialEq)]
pub enum Bind {
    /// A NULL, which the driver binds with no type of its own. An empty
    /// text is this one: Oracle does not tell `''` from NULL.
    Null,
    /// A number as decimal text (`19.5`, `-3`, `1e300`, `1` and `0` for a
    /// boolean, which a 19c column has no type for): bound as a NUMBER, so
    /// that it compares with a NUMBER column as a number, and not as a text
    /// or a BINARY_DOUBLE, which the column would be converted to.
    Number(String),
    /// A text, bound as VARCHAR2 or NVARCHAR2 by the driver.
    Text(String),
}

impl std::fmt::Debug for Bind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Null => "Null",
            Self::Number(_) => "Number(..)",
            Self::Text(_) => "Text(..)",
        })
    }
}

impl Bind {
    fn of(param: &Param) -> Self {
        match param {
            Param::Null => Self::Null,
            Param::Bool(flag) => Self::Number(u8::from(*flag).to_string()),
            Param::Int(number) => Self::Number(number.to_string()),
            // The shortest text that reads back as the same f64. The check
            // already refused NaN and the infinities.
            Param::Float(number) => Self::Number(number.to_string()),
            Param::Text(text) if text.is_empty() => Self::Null,
            Param::Text(text) => Self::Text(text.clone()),
        }
    }
}

/// The values of `read` for Oracle, one for each distinct `:n` of its text,
/// by that number, in the order the numbers first stand in the text: `:2,
/// :1, :2` is `[(2, …), (1, …)]`, which is the order a driver that binds by
/// position takes, and the numbers are the names of one that binds by name.
/// A value no placeholder takes is not in it (the check refuses one).
pub fn binds(read: &Read) -> Vec<(usize, Bind)> {
    let mut seen = Vec::new();
    for &position in read.positions() {
        if !seen.contains(&position) {
            seen.push(position);
        }
    }
    seen.into_iter()
        .filter_map(|position| {
            let param = read.params().get(position - 1)?;
            Some((position, Bind::of(param)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{Param, check_read};
    use super::*;
    use crate::Dialect;

    fn refused(sql: &str) -> Refusal {
        match check_read(Dialect::Oracle, sql, &[]) {
            Ok(_) => panic!("let through: {sql}"),
            Err(refusal) => refusal,
        }
    }

    fn passes(sql: &str) {
        if let Err(refusal) = check_read(Dialect::Oracle, sql, &[]) {
            panic!("{sql}: {refusal:?}");
        }
    }

    #[test]
    fn reads_pass() {
        for sql in [
            "SELECT 1 FROM dual",
            "select * from hr.employees where employee_id = 100;",
            "WITH e AS (SELECT * FROM emp) SELECT * FROM e",
            "SELECT * FROM emp FETCH FIRST 10 ROWS ONLY",
            "SELECT /*+ FULL(e) */ * FROM emp e",
            "SELECT/**/1 FROM dual",
            "SELECT 'dbms_lock.sleep(1)' FROM dual",
            "SELECT q'[utl_http.request('x')]' FROM dual",
            "SELECT \"a@b\" FROM t -- user@host",
            "SELECT 'a@b' FROM dual",
            "SELECT e.id FROM emp e, dept d WHERE e.d = d.id(+)",
        ] {
            passes(sql);
        }
        let sent = check_read(
            Dialect::Oracle,
            "SELECT * FROM t WHERE a = :1",
            &[Param::Int(1)],
        );
        assert!(sent.is_ok(), "{sent:?}");
    }

    #[test]
    fn packages_are_refused_wherever_they_stand() {
        for sql in [
            "SELECT dbms_lock.sleep(5) FROM dual",
            "SELECT DBMS_SCHEDULER.create_job(1) FROM dual",
            "SELECT utl_http.request('http://x') FROM dual",
            "SELECT sys.dbms_lock.sleep(1) FROM dual",
            "SELECT dbms_random.value FROM dual",
            "SELECT \"DBMS_PIPE\".receive_message('a') FROM dual",
            "SELECT * FROM TABLE(dbms_xplan.display)",
        ] {
            assert!(
                matches!(refused(sql), Refusal::FunctionNotAllowed(_)),
                "{sql}"
            );
        }
    }

    #[test]
    fn a_database_link_is_refused() {
        for sql in [
            "SELECT * FROM emp@remote",
            "SELECT * FROM emp @ remote",
            "SELECT * FROM emp@\"REMOTE.DB\"",
        ] {
            assert_eq!(
                refused(sql),
                Refusal::NotAllowed("A database link (@name)".into()),
                "{sql}"
            );
        }
    }

    #[test]
    fn inline_plsql_nextval_and_explain_plan_are_refused() {
        assert!(matches!(
            refused("WITH FUNCTION f RETURN NUMBER IS BEGIN RETURN 1 END SELECT f FROM dual"),
            Refusal::NotAllowed(_)
        ));
        // Its own semicolons split it into statements first.
        refused("WITH FUNCTION f RETURN NUMBER IS BEGIN RETURN 1; END; SELECT f FROM dual");
        assert_eq!(
            refused("SELECT s.nextval FROM dual"),
            Refusal::NotAllowed("A sequence's NEXTVAL".into())
        );
        assert!(matches!(
            refused("EXPLAIN PLAN FOR SELECT 1 FROM dual"),
            Refusal::NotAllowed(_) | Refusal::NotParsed
        ));
    }

    #[test]
    fn writes_locks_and_blocks_are_refused() {
        for sql in [
            "INSERT INTO t VALUES (1)",
            "UPDATE t SET a = 1",
            "DELETE FROM t",
            "MERGE INTO t USING s ON (t.a = s.a) WHEN MATCHED THEN UPDATE SET t.b = 1",
            "CREATE TABLE t (a NUMBER)",
            "DROP TABLE t",
            "TRUNCATE TABLE t",
            "BEGIN NULL; END;",
            "CALL p()",
            "SELECT * FROM t FOR UPDATE",
            "SELECT * FROM t FOR UPDATE NOWAIT",
            "SELECT a INTO x FROM t",
            "SELECT 1 FROM dual; SELECT 2 FROM dual",
        ] {
            refused(sql);
        }
    }

    #[test]
    fn binds_are_numbered_and_counted() {
        let ask =
            |sql: &str, count: usize| check_read(Dialect::Oracle, sql, &vec![Param::Int(1); count]);
        assert!(ask("SELECT :1, :2, :1 FROM dual", 2).is_ok());
        assert!(matches!(
            ask("SELECT :1, :2 FROM dual", 1),
            Err(Refusal::InvalidParams(_))
        ));
        assert!(matches!(
            ask("SELECT :id FROM dual", 1),
            Err(Refusal::InvalidParams(_))
        ));
        assert!(ask("SELECT ':1' FROM dual", 0).is_ok());
    }

    #[test]
    fn only_oracles_own_functions_are_called() {
        for sql in [
            "SELECT NVL(a, 0), TO_CHAR(d, 'YYYY'), COUNT(*) FROM t GROUP BY a, d",
            "SELECT CAST(a AS NUMBER(10, 2)), CAST(b AS VARCHAR2(30)) FROM t",
            "SELECT RANK() OVER (PARTITION BY a ORDER BY b) FROM t",
            "SELECT LISTAGG(n, ',') WITHIN GROUP (ORDER BY n) FROM t",
            "SELECT * FROM t WHERE a IN (SELECT a FROM u) AND EXISTS (SELECT 1 FROM v)",
            "SELECT * FROM a JOIN b ON (a.x = b.x) WHERE (a.y > 1 OR a.z < 2)",
            "SELECT * FROM t CONNECT BY PRIOR id = parent START WITH (id = 1)",
            "SELECT INTERVAL '1' DAY(3) FROM dual",
            "SELECT * FROM t UNION ALL (SELECT * FROM u)",
            "WITH r (n) AS (SELECT 1 FROM dual UNION ALL SELECT n + 1 FROM r WHERE n < 5) \
             SELECT n FROM r",
            "WITH x (a, b) AS (SELECT 1, 2 FROM dual) SELECT a FROM x",
            "SELECT SYS_CONNECT_BY_PATH(n, '/') FROM t CONNECT BY PRIOR id = pid",
        ] {
            passes(sql);
        }
        for (sql, name) in [
            ("SELECT my_fn(1) FROM dual", "my_fn"),
            ("SELECT hr.my_fn(1) FROM dual", "hr.my_fn"),
            ("SELECT mypkg.f(1) FROM dual", "mypkg.f"),
            ("SELECT \"NVL\"(a, 1) FROM t", "NVL"),
            (
                "SELECT sys_context('USERENV', 'DB_NAME') FROM dual",
                "sys_context",
            ),
            ("SELECT XMLTYPE('<a/>') FROM dual", "XMLTYPE"),
            (
                "SELECT httpuritype('http://x').getclob() FROM dual",
                "httpuritype",
            ),
            ("SELECT * FROM TABLE(my_pipe(1))", "my_pipe"),
            (
                "WITH f (a) AS (SELECT 1 FROM dual) SELECT f(2) FROM dual",
                "f",
            ),
        ] {
            assert_eq!(
                refused(sql),
                Refusal::FunctionNotAllowed(name.into()),
                "{sql}"
            );
        }
    }

    #[test]
    fn what_the_parser_fails_on_is_named_with_what_to_write() {
        for (sql, what) in [
            (
                "SELECT MIN(sal) KEEP (DENSE_RANK FIRST ORDER BY hire) FROM emp GROUP BY d",
                "KEEP (DENSE_RANK …)",
            ),
            (
                "SELECT n FROM t CONNECT BY PRIOR id = pid ORDER SIBLINGS BY n",
                "ORDER SIBLINGS BY",
            ),
            (
                "SELECT * FROM emp AS OF TIMESTAMP SYSTIMESTAMP - 1",
                "a flashback query (AS OF, VERSIONS BETWEEN)",
            ),
            (
                "SELECT * FROM t MODEL DIMENSION BY (a) MEASURES (b) RULES (b[1] = 2)",
                "the MODEL clause",
            ),
            (
                "SELECT * FROM t PIVOT XML (SUM(a) FOR b IN (ANY))",
                "PIVOT XML",
            ),
        ] {
            let Refusal::Unsupported { what: said, .. } = refused(sql) else {
                panic!("{sql}");
            };
            assert_eq!(said, what, "{sql}");
        }
        assert_eq!(refused("SELECT FROM WHERE ("), Refusal::NotParsed);
    }

    #[test]
    fn an_oracle_connection_with_a_rule_that_hides_or_masks_is_not_used() {
        use crate::agent::{ColumnName, Sources, TableName, Tables, kept};
        let name = || TableName {
            schema: None,
            name: "SALARIES".into(),
        };
        let hides = Sources::person(Tables::AllExcept(vec![name()]), Vec::new());
        let only = Sources::person(Tables::Only(vec![name()]), Vec::new());
        let masks = Sources::person(
            Tables::All,
            vec![ColumnName {
                schema: None,
                table: "SALARIES".into(),
                column: "SSN".into(),
            }],
        );
        for sources in [&hides, &only, &masks] {
            assert_eq!(
                kept(Dialect::Oracle, sources),
                Err(Refusal::NotKeptOnOracle)
            );
            assert_eq!(kept(Dialect::Postgres, sources), Ok(()));
        }
        assert_eq!(kept(Dialect::Oracle, &Sources::default()), Ok(()));
        assert_eq!(Refusal::NotKeptOnOracle.code(), "connection_unavailable");
    }

    #[test]
    fn values_bind_to_their_numbers_by_type() {
        let read = check_read(
            Dialect::Oracle,
            "SELECT * FROM t WHERE a = :2 OR b = :1 OR c = :2 OR d = :3 OR e = :4 OR f = :5",
            &[
                Param::Text("it's".into()),
                Param::Float(19.5),
                Param::Bool(true),
                Param::Text(String::new()),
                Param::Int(-3),
            ],
        );
        let read = read.unwrap_or_else(|refusal| panic!("{refusal:?}"));
        assert_eq!(read.positions(), [2, 1, 2, 3, 4, 5]);
        assert_eq!(
            binds(&read),
            [
                (2, Bind::Number("19.5".into())),
                (1, Bind::Text("it's".into())),
                (3, Bind::Number("1".into())),
                (4, Bind::Null),
                (5, Bind::Number("-3".into())),
            ]
        );
        assert_eq!(format!("{:?}", Bind::Text("secret".into())), "Text(..)");
    }
}
