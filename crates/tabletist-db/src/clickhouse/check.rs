//! The one statement a connection sends for itself: who answers, and
//! whether a statement of the session's can be seen where it runs. Its
//! text is fixed, with nothing from a person in it.

use crate::{Error, Result, RowPage, Value};

/// What the server said of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub version: String,
    /// The zone it shows a `DateTime` in where the column names none.
    pub zone: String,
    /// Its `serverUUID()`, which it keeps over restarts: two servers behind
    /// one address have two.
    pub(super) id: String,
}

/// How long the server may take over the statement, in seconds, by its own
/// clock.
pub(super) const MAX_SECONDS: &str = "10";

/// The statement, sent under the `query_id` `id`. It counts itself in
/// `system.processes`, by the id the server gave it and by the one it was
/// sent with: a proxy that puts its own in their place would leave a kill
/// with nothing to find.
pub(super) fn statement(id: &str) -> String {
    // `id` is ours (`query_id`): letters, digits and dashes only.
    format!(
        "SELECT version(), timezone(), toString(serverUUID()), count() FROM system.processes \
         WHERE query_id = currentQueryID() AND query_id = '{id}'"
    )
}

/// Why a session that cannot see its own statements is refused: it could
/// not tell a statement that stopped from one it is not shown.
const UNSEEN: &str = "ClickHouse does not show this user its own statements in \
     system.processes, so a statement could not be stopped for certain";

/// Two answers from two servers, on the connections of one session.
pub(super) const TWO_SERVERS: &str = "this address leads to more than one ClickHouse server; \
     connect to one of them, not to a load balancer";

const NOT_CLICKHOUSE: &str = "the server did not answer as ClickHouse does";

impl Server {
    pub(super) fn read(page: &RowPage) -> Result<Self> {
        let odd = || Error::query(NOT_CLICKHOUSE);
        let [row] = page.rows.as_slice() else {
            return Err(odd());
        };
        let [
            Value::Text(version),
            Value::Text(zone),
            Value::Text(id),
            Value::Int(seen),
        ] = row.as_slice()
        else {
            return Err(odd());
        };
        if page.has_more || !is_plain(version, 64) || !is_plain(zone, 64) || !is_id(id) {
            return Err(odd());
        }
        match seen {
            1 => Ok(Self {
                version: version.to_string(),
                zone: zone.to_string(),
                id: id.to_string(),
            }),
            0 => Err(Error::query(UNSEEN)),
            _ => Err(odd()),
        }
    }
}

/// Whether `text` can be shown as it is: some, printable and short.
fn is_plain(text: &str, most: usize) -> bool {
    !text.is_empty() && text.len() <= most && text.bytes().all(|byte| (b' '..=b'~').contains(&byte))
}

/// Whether `text` is a UUID other than the nil one, which a server without
/// its own would give.
fn is_id(text: &str) -> bool {
    let shaped = text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        });
    shaped && text.bytes().any(|byte| !matches!(byte, b'0' | b'-'))
}

/// `error` without a word of the server's: ClickHouse names the user and
/// the database in its messages, and what stands before it (a proxy's
/// page) could repeat a whole request, the password's header with it. Its
/// code stays, and says what is wrong.
pub(super) fn quiet(error: Error) -> Error {
    let code = match error {
        Error::Auth(_) => return refused_login(),
        Error::Query { code, .. } => code.filter(|code| code.len() <= 6),
        other => return other,
    };
    let message = match code.as_deref() {
        // UNKNOWN_USER, WRONG_PASSWORD: older servers' for a refused login.
        Some("192" | "193") => return refused_login(),
        // UNKNOWN_DATABASE
        Some("81") => "the server has no such database".to_owned(),
        // READONLY: 1 takes no setting, and 2 does not take `readonly = 1`,
        // which no statement goes without.
        Some("164") => "the user's settings profile sets readonly, so ClickHouse refuses the \
                        settings Tabletist reads with (readonly = 1 for each statement); connect \
                        as a user whose profile does not set it"
            .to_owned(),
        // ACCESS_DENIED
        Some("497") => "the user may not read system.processes, which stopping a statement \
                        needs; an administrator can GRANT SELECT ON system.processes to the user"
            .to_owned(),
        Some(code) => format!("ClickHouse refused the connection's check (error {code})"),
        None => NOT_CLICKHOUSE.to_owned(),
    };
    Error::Query {
        code,
        message,
        detail: None,
        hint: None,
        named: Box::default(),
    }
}

fn refused_login() -> Error {
    Error::Auth("the server refused the user or the password".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "bfe604b9-c12a-49aa-9bc1-73c64d3921bf";

    fn page(cells: Vec<Value>) -> RowPage {
        RowPage {
            columns: Vec::new(),
            rows: vec![cells],
            has_more: false,
            ordered_by_key: false,
            elapsed: std::time::Duration::ZERO,
            positions: None,
        }
    }

    fn answer(version: &str, zone: &str, id: &str, seen: i64) -> Result<Server> {
        Server::read(&page(vec![
            Value::Text(version.into()),
            Value::Text(zone.into()),
            Value::Text(id.into()),
            Value::Int(seen),
        ]))
    }

    #[test]
    fn an_answer_is_taken_only_whole_and_only_seen() {
        let server = answer("25.8.33.6", "Etc/UTC", ID, 1).unwrap();
        assert_eq!(
            (server.version.as_str(), server.zone.as_str()),
            ("25.8.33.6", "Etc/UTC")
        );
        let unseen = answer("25.8.33.6", "UTC", ID, 0).unwrap_err();
        assert!(unseen.to_string().contains("system.processes"), "{unseen}");
        let long = "1".repeat(65);
        for (version, zone, id, seen) in [
            ("", "UTC", ID, 1),
            ("25.8", "", ID, 1),
            ("25.8\u{1b}[2J", "UTC", ID, 1),
            (long.as_str(), "UTC", ID, 1),
            ("25.8", "UTC", "", 1),
            ("25.8", "UTC", "00000000-0000-0000-0000-000000000000", 1),
            ("25.8", "UTC", "bfe604b9-c12a-49aa-9bc1-73c64d3921b'", 1),
            ("25.8", "UTC", ID, 2),
            ("25.8", "UTC", ID, -1),
        ] {
            let error = answer(version, zone, id, seen).unwrap_err();
            assert_eq!(error, Error::query(NOT_CLICKHOUSE), "{version} {id} {seen}");
        }
        for odd in [
            RowPage {
                rows: Vec::new(),
                ..page(Vec::new())
            },
            page(Vec::new()),
            page(vec![Value::Int(1)]),
        ] {
            assert_eq!(Server::read(&odd), Err(Error::query(NOT_CLICKHOUSE)));
        }
    }

    #[test]
    fn a_servers_words_are_never_repeated() {
        let from = |code: Option<&str>| {
            quiet(Error::Query {
                code: code.map(str::to_owned),
                message: "X-ClickHouse-Key: PRIVATE".into(),
                detail: Some("PRIVATE".into()),
                hint: Some("PRIVATE".into()),
                named: Box::default(),
            })
        };
        for code in [None, Some("81"), Some("164"), Some("497"), Some("60")] {
            let error = from(code);
            assert!(
                !format!("{error:?}{error}").contains("PRIVATE"),
                "{error:?}"
            );
            let Error::Query { code: kept, .. } = &error else {
                panic!("{error:?}");
            };
            assert_eq!(kept.as_deref(), code);
        }
        for refused in [
            from(Some("192")),
            from(Some("193")),
            quiet(Error::Auth("PRIVATE".into())),
        ] {
            assert_eq!(refused, refused_login());
        }
        assert_eq!(quiet(Error::Timeout), Error::Timeout);
    }
}
