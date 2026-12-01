//! What an agent's read may hold on Oracle, beyond what every dialect
//! refuses ([`super::check_read`]). Oracle's read-only fence is weaker than
//! the other engines': a function the users wrote may run an autonomous
//! transaction, which `SET TRANSACTION READ ONLY` does not stop, and the
//! supplied packages reach files, sockets, mail and other sessions. So the
//! check here refuses the packages by name, database links, inline PL/SQL,
//! and sequences' `NEXTVAL`, in both readings of the text.

use sqlparser::tokenizer::Token;

use super::{Piece, Refusal};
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
        return Ok(());
    }
    let next = match pieces.get(index + 1) {
        Some(Piece::Word {
            text,
            quoted: false,
        }) => Some(text.to_ascii_lowercase()),
        _ => None,
    };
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
}
