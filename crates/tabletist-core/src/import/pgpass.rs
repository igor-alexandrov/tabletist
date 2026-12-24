//! libpq's password file: `hostname:port:database:username:password`, one
//! entry a line, `#` lines left out. A `:` or `\` inside a field is
//! written `\:` or `\\`. A field of `*` matches anything: a pattern, so a
//! host of `*` is no one server, and a port, database or user of `*` names
//! none. The password is the rest of the line, and is never kept.

use std::collections::HashSet;

use tabletist_db::{ConnectSpec, Driver};

use super::{Candidate, Note, Skipped, Why, made_name, port, tcp_host};
use crate::connections::PasswordMode;

/// The four fields before the password, unescaped, where `line` has a
/// password after them. The password is passed over, never copied.
pub(super) fn fields(line: &str) -> Option<[String; 4]> {
    let mut fields: [String; 4] = Default::default();
    let mut chars = line.chars();
    for field in &mut fields {
        loop {
            match chars.next()? {
                ':' => break,
                '\\' => field.push(chars.next()?),
                other => field.push(other),
            }
        }
    }
    Some(fields)
}

/// The entries of a password file, and those that are no one server.
pub(super) fn parse(text: &str) -> (Vec<Candidate>, Vec<Skipped>) {
    let (mut candidates, mut skipped) = (Vec::<Candidate>::new(), Vec::new());
    let mut seen = HashSet::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.trim().is_empty() || trimmed.trim_start().starts_with('#') {
            continue;
        }
        // A line that cannot be read is named by its number alone: any of
        // it may be a password.
        let Some([host, port_text, database, user]) = fields(trimmed) else {
            skipped.push(Skipped {
                name: String::new(),
                why: Why::Line(index + 1),
            });
            continue;
        };
        let default = Driver::Postgres.default_port();
        let name = made_name(&user, &host, default, Driver::Postgres, &database);
        let mut notes = vec![Note::PasswordLeft];
        let host = match host.as_str() {
            "*" => Err(Why::AnyHost),
            host => tcp_host(host),
        };
        let port = match port_text.as_str() {
            "*" => {
                notes.push(Note::AnyPort);
                Ok(Driver::Postgres.default_port())
            }
            text => port(text, Driver::Postgres),
        };
        let (host, port) = match (host, port) {
            (Ok(host), Ok(port)) => (host, port),
            (Err(why), _) | (_, Err(why)) => {
                skipped.push(Skipped { name, why });
                continue;
            }
        };
        let database = match database.as_str() {
            "*" => {
                notes.push(Note::AnyDatabase);
                String::new()
            }
            other => other.to_owned(),
        };
        let user = match user.as_str() {
            "*" => {
                notes.push(Note::AnyUser);
                String::new()
            }
            other => other.to_owned(),
        };
        let spec = ConnectSpec {
            driver: Driver::Postgres,
            host,
            port,
            user,
            database,
            ..ConnectSpec::default()
        };
        // libpq takes the first line that matches: a second line for the
        // same server is the same connection, as `same_target` has it. A set,
        // since a file may have hundreds of thousands of lines.
        if !seen.insert((
            spec.host.to_ascii_lowercase(),
            spec.port,
            spec.database.clone(),
            spec.user.clone(),
        )) {
            continue;
        }
        candidates.push(Candidate {
            name: made_name(
                &spec.user,
                &spec.host,
                spec.port,
                spec.driver,
                &spec.database,
            ),
            group: None,
            spec,
            ssh_secret: PasswordMode::None,
            environment: None,
            notes,
        });
    }
    (candidates, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_becomes_a_connection_without_its_password() {
        let (found, skipped) = parse("db.example.com:5433:bookshop:reader:s3cret:with:colons\n");
        assert!(skipped.is_empty());
        let [one] = found.as_slice() else {
            panic!("{found:?}")
        };
        assert_eq!(one.spec.host, "db.example.com");
        assert_eq!(one.spec.port, 5433);
        assert_eq!(one.spec.database, "bookshop");
        assert_eq!(one.spec.user, "reader");
        assert_eq!(one.name, "reader@db.example.com:5433/bookshop");
        assert_eq!(one.notes, vec![Note::PasswordLeft]);
        assert!(!format!("{found:?}").contains("s3cret"));
    }

    #[test]
    fn escaped_colons_and_backslashes_stay_in_their_field() {
        let (found, _) = parse(r"db:5432:my\:db:us\\er:pw");
        assert_eq!(found[0].spec.database, "my:db");
        assert_eq!(found[0].spec.user, r"us\er");
        assert_eq!(fields(r"a:b:c:d"), None);
        assert_eq!(
            fields(r"a:b:c:d:"),
            Some(["a", "b", "c", "d"].map(String::from))
        );
    }

    #[test]
    fn wildcards_are_patterns_not_values() {
        let text = "\
# comments and blank lines are left out

*:*:*:postgres:pw
localhost:*:*:*:pw
/var/run/postgresql:5432:shop:me:pw
db:port:shop:me:pw
only:two
";
        let (found, skipped) = parse(text);
        let [local] = found.as_slice() else {
            panic!("{found:?}")
        };
        assert_eq!(local.spec.host, "localhost");
        assert_eq!(local.spec.port, 5432);
        assert_eq!(local.spec.database, "");
        assert_eq!(local.spec.user, "");
        assert_eq!(
            local.notes,
            vec![
                Note::PasswordLeft,
                Note::AnyPort,
                Note::AnyDatabase,
                Note::AnyUser
            ]
        );
        let whys: Vec<_> = skipped.iter().map(|each| each.why.clone()).collect();
        assert_eq!(
            whys,
            vec![
                Why::AnyHost,
                Why::Socket,
                Why::Port("port".into()),
                Why::Line(7)
            ]
        );
    }

    #[test]
    fn a_line_that_cannot_be_read_never_shows_what_it_holds() {
        // A password alone, a line cut short, a backslash at the end.
        let text = "hunter2\nhost:5432:hunter3\nhost:5432:db:user\\";
        let (found, skipped) = parse(text);
        assert!(found.is_empty());
        assert_eq!(skipped.len(), 3);
        let shown = format!("{skipped:?}");
        assert!(!shown.contains("hunter"), "{shown}");
        assert!(skipped.iter().all(|each| each.name.is_empty()));
        assert_eq!(skipped[0].why.detail().as_deref(), Some("1"));
    }

    #[test]
    fn the_first_line_for_a_server_wins() {
        let (found, _) =
            parse("db:5432:shop:me:one\ndb:5432:shop:me:two\ndb:5432:shop:you:three\n");
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn repeated_servers_are_left_out_and_the_rest_keep_their_order() {
        // The host's case is no difference, a port of `*` is the default
        // one; the database's and the user's case are.
        let text = "\
Zeta:5432:shop:me:one
alpha:5432:shop:me:two
zeta:*:shop:me:three
ALPHA:5432:shop:me:four
alpha:5433:shop:me:five
alpha:5432:Shop:me:six
alpha:5432:shop:Me:seven
";
        let (found, skipped) = parse(text);
        assert!(skipped.is_empty(), "{skipped:?}");
        let names: Vec<_> = found.iter().map(|each| each.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "me@Zeta/shop",
                "me@alpha/shop",
                "me@alpha:5433/shop",
                "me@alpha/Shop",
                "Me@alpha/shop"
            ]
        );
        // The first line's own notes stand, not the wildcard's.
        assert_eq!(found[0].notes, vec![Note::PasswordLeft]);
    }
}
