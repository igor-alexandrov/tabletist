//! JDBC URLs as DBeaver keeps them: `jdbc:postgresql://host:port/db?…`,
//! `jdbc:postgresql:db`, `jdbc:mysql://…`, `jdbc:mariadb://…` and
//! `jdbc:sqlite:path`. Several hosts, and MySQL's load-balancing and
//! replication URLs, are ways in Tabletist does not take.

use std::collections::HashMap;

use tabletist_db::Driver;

use super::Why;

/// What a JDBC URL names.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Jdbc {
    pub host: String,
    pub port: Option<u16>,
    pub database: String,
    pub user: Option<String>,
    /// Whether the URL holds a password, which is not kept.
    pub password: bool,
    /// The query's parameters as the driver reads them. pgJDBC's are the
    /// last of each name, without those of the target, which are in it.
    pub params: Vec<(String, String)>,
    /// pgJDBC's that a later one of the same name replaced.
    pub replaced: Vec<(String, String)>,
}

/// The engine a JDBC URL is for, and the rest after its `jdbc:name:`.
pub(super) fn engine(url: &str) -> Result<(Driver, &str), Why> {
    let url = url.trim();
    let rest = url
        .get(..5)
        .filter(|head| head.eq_ignore_ascii_case("jdbc:"))
        .map(|_| &url[5..])
        .ok_or(Why::Url)?;
    let (scheme, rest) = rest.split_once(':').ok_or(Why::Url)?;
    let driver = match scheme.to_ascii_lowercase().as_str() {
        "postgresql" | "postgres" => Driver::Postgres,
        "mysql" | "mariadb" => Driver::MySql,
        "sqlite" => Driver::Sqlite,
        other => return Err(Why::Engine(other.to_owned())),
    };
    Ok((driver, rest))
}

/// A server's URL: what follows `jdbc:postgresql:` or `jdbc:mysql:`.
pub(super) fn server(driver: Driver, rest: &str) -> Result<Jdbc, Why> {
    match driver {
        Driver::Postgres => return postgres(rest),
        Driver::MySql
        | Driver::Sqlite
        | Driver::BigQuery
        | Driver::Redis
        | Driver::Files
        | Driver::ClickHouse => {}
    }
    let Some(after) = rest.strip_prefix("//") else {
        // `jdbc:mysql:loadbalance://…`, `jdbc:mysql:replication://…`.
        return Err(match rest.split_once("://") {
            Some((kind, _)) => Why::Route(kind.to_owned()),
            None => Why::Url,
        });
    };
    let authority = after.split(['/', '?']).next().unwrap_or("");
    if authority.contains(',') {
        return Err(Why::SeveralHosts);
    }
    let parsed = url::Url::parse(&format!("jdbc://{after}")).map_err(|_| Why::Url)?;
    let host = parsed
        .host_str()
        .unwrap_or("")
        .trim_start_matches('[')
        .trim_end_matches(']');
    Ok(Jdbc {
        host: if host.is_empty() { "localhost" } else { host }.to_owned(),
        port: parsed.port(),
        database: decode(parsed.path().trim_start_matches('/')),
        user: Some(decode(parsed.username())).filter(|user| !user.is_empty()),
        password: parsed.password().is_some(),
        params: params(parsed.query().unwrap_or("")),
        replaced: Vec::new(),
    })
}

/// What of a connection's address a pgJDBC setting names.
#[derive(Clone, Copy)]
pub(super) enum Target {
    Host,
    Port,
    Database,
}

impl Target {
    pub(super) fn of(key: &str) -> Option<Self> {
        match key.to_ascii_lowercase().as_str() {
            "host" | "pghost" => Some(Self::Host),
            "port" | "pgport" => Some(Self::Port),
            "dbname" | "pgdbname" => Some(Self::Database),
            _ => None,
        }
    }
}

/// A host without the brackets of an IPv6 address.
pub(super) fn bare(host: &str) -> &str {
    host.trim().trim_start_matches('[').trim_end_matches(']')
}

/// pgJDBC's URL, read as its `Driver.parseURL` does: the query's `host`,
/// `port` and `dbname` stand over the address, the last of a repeated
/// parameter counts, and only what is left then is checked.
fn postgres(rest: &str) -> Result<Jdbc, Why> {
    let (server, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, database) = match server.strip_prefix("//") {
        Some(after) => after.split_once('/').unwrap_or((after, "")),
        None => match server.split_once("://") {
            Some((kind, _)) => return Err(Why::Route(kind.to_owned())),
            // `jdbc:postgresql:bookshop`: the database on localhost.
            None => ("", server),
        },
    };
    // pgJDBC takes no `/` in a database's name, nor credentials before an
    // `@`: it would read them as the host and the port.
    if database.contains('/') || authority.contains('@') {
        return Err(Why::Url);
    }
    let database = form_decode(database)?;
    let (address, port) = if authority.contains(',') {
        // Several ports with the hosts: replacing only one of the two
        // leaves them unequal, which pgJDBC refuses.
        (authority, Some(","))
    } else {
        match authority.rfind(':') {
            Some(colon) if authority.rfind(']').is_none_or(|end| end < colon) => (
                &authority[..colon],
                Some(&authority[colon + 1..]).filter(|port| !port.is_empty()),
            ),
            _ => (authority, None),
        }
    };
    let (mut new_host, mut new_port, mut new_database) = (None, None, None);
    let (mut params, mut replaced) = (Vec::<(String, String)>::new(), Vec::new());
    // Where in `params` each name is.
    let mut places = HashMap::<&str, usize>::new();
    for token in query.split('&').filter(|token| !token.is_empty()) {
        let (key, value) = match token.split_once('=') {
            Some((key, value)) => (key, Some(form_decode(value)?)),
            None => (token, None),
        };
        let Some(target) = Target::of(key) else {
            // A name is taken as written: `%68ost` is not its `host`.
            let value = value.unwrap_or_default();
            match places.get(key).and_then(|at| params.get_mut(*at)) {
                Some((_, was)) => {
                    replaced.push((key.to_owned(), std::mem::replace(was, value)));
                }
                None => {
                    places.insert(key, params.len());
                    params.push((key.to_owned(), value));
                }
            }
            continue;
        };
        // `host`, `port` and `dbname` are read in any case, but only with
        // a value; their own names only as they are. Another spelling is
        // refused rather than passed over.
        let read = match key {
            "PGHOST" | "PGPORT" | "PGDBNAME" => true,
            _ => value.is_some() && !key.to_ascii_lowercase().starts_with("pg"),
        };
        if !read {
            return Err(Why::Target);
        }
        let value = value.unwrap_or_default();
        match target {
            Target::Host => new_host = Some(value),
            Target::Port => new_port = Some(value),
            Target::Database => new_database = Some(value),
        }
    }
    if [&new_host, &new_port, &new_database]
        .into_iter()
        .flatten()
        .any(|value| value.trim().is_empty())
    {
        return Err(Why::Target);
    }
    let host = match &new_host {
        Some(host) => bare(host),
        None => address_host(address)?,
    };
    let port = new_port.as_deref().or(port);
    if host.contains(',') || port.is_some_and(|port| port.contains(',')) {
        return Err(Why::SeveralHosts);
    }
    let user = places.get("user").and_then(|at| params.get(*at));
    Ok(Jdbc {
        host: host.to_owned(),
        port: port
            .map(|port| super::port(port, Driver::Postgres))
            .transpose()?,
        database: new_database.unwrap_or(database),
        user: user.map(|(_, user)| user.clone()),
        password: false,
        params,
        replaced,
    })
}

/// The host in a pgJDBC URL's address: localhost where there is none.
fn address_host(address: &str) -> Result<&str, Why> {
    if address.is_empty() {
        return Ok("localhost");
    }
    if address.contains(',') {
        return Err(Why::SeveralHosts);
    }
    if address.starts_with('[') {
        let host = bare(address);
        return match host.parse::<std::net::Ipv6Addr>() {
            Ok(_) => Ok(host),
            Err(_) => Err(Why::Url),
        };
    }
    let odd = |each: char| each.is_whitespace() || each.is_control() || ":[]<>#\\^|".contains(each);
    if address.contains(odd) {
        return Err(Why::Url);
    }
    Ok(address)
}

/// A value as Java's `URLDecoder` reads it: a `+` is a space, and a `%`
/// that encodes nothing makes pgJDBC refuse the URL.
fn form_decode(text: &str) -> Result<String, Why> {
    let whole = text.split('%').skip(1).all(|after| {
        after
            .as_bytes()
            .get(..2)
            .is_some_and(|code| code.iter().all(u8::is_ascii_hexdigit))
    });
    if !whole {
        return Err(Why::Url);
    }
    Ok(decode(&text.replace('+', " ")))
}

/// A SQLite URL's file: what follows `jdbc:sqlite:`, without its query
/// (which may name a password, and is dropped). `//` then a host or
/// credentials is no file of this machine: refused, never kept as a path.
pub(super) fn sqlite(rest: &str) -> Result<String, Why> {
    let path = rest.split('?').next().unwrap_or("");
    let path = match path.strip_prefix("//") {
        Some(after) if after.starts_with('/') => after,
        Some(_) => return Err(Why::Url),
        None => path,
    };
    if path.is_empty() || path.starts_with(":memory:") {
        return Err(Why::Url);
    }
    Ok(path.to_owned())
}

fn decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}

fn params(query: &str) -> Vec<(String, String)> {
    url::form_urlencoded::parse(query.as_bytes())
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(url: &str) -> Result<(Driver, Jdbc), Why> {
        let (driver, rest) = engine(url)?;
        Ok((driver, server(driver, rest)?))
    }

    #[test]
    fn a_server_url_gives_its_parts() {
        let (driver, jdbc) =
            read("jdbc:postgresql://db.example.com:6432/book%20shop?sslmode=verify-full&ssl=true")
                .unwrap();
        assert_eq!(driver, Driver::Postgres);
        assert_eq!(jdbc.host, "db.example.com");
        assert_eq!(jdbc.port, Some(6432));
        assert_eq!(jdbc.database, "book shop");
        assert_eq!(
            jdbc.params,
            vec![
                ("sslmode".into(), "verify-full".into()),
                ("ssl".into(), "true".into())
            ]
        );
        let (_, jdbc) = read("jdbc:mariadb://[::1]/shop").unwrap();
        assert_eq!(jdbc.host, "::1");
        assert_eq!(jdbc.port, None);
        let (_, jdbc) = read("jdbc:postgresql:bookshop").unwrap();
        assert_eq!(
            (jdbc.host.as_str(), jdbc.database.as_str()),
            ("localhost", "bookshop")
        );
        // The short form is encoded as the long one is.
        let (_, jdbc) = read("jdbc:postgresql:book%20shop?user=reader").unwrap();
        assert_eq!(jdbc.database, "book shop");
        let (_, jdbc) = read("jdbc:mysql://me:pw@db/shop").unwrap();
        assert_eq!(jdbc.user.as_deref(), Some("me"));
        assert!(jdbc.password);
        assert!(!format!("{jdbc:?}").contains("pw"));
    }

    #[test]
    fn only_pgjdbc_takes_a_parameters_name_as_written() {
        let params = |url: &str| read(url).unwrap().1.params;
        let raw = vec![
            ("%68ost".to_owned(), "a b".to_owned()),
            ("options".to_owned(), "c=d#e".to_owned()),
            ("ssl".to_owned(), String::new()),
        ];
        let query = "%68ost=a+b&&options=c%3Dd#e&ssl";
        assert_eq!(params(&format!("jdbc:postgresql://db/shop?{query}")), raw);
        assert_eq!(params(&format!("jdbc:postgresql:shop?{query}")), raw);
        for scheme in ["mysql", "mariadb"] {
            assert_eq!(
                params(&format!("jdbc:{scheme}://db/shop?%73slMode=a+b")),
                vec![("sslMode".to_owned(), "a b".to_owned())],
                "{scheme}"
            );
        }
    }

    #[test]
    fn a_pgjdbc_value_is_decoded_as_a_form_and_mysqls_database_is_not() {
        for url in ["jdbc:postgresql:a+b%2Bc", "jdbc:postgresql://db/a+b%2Bc"] {
            assert_eq!(read(url).unwrap().1.database, "a b+c", "{url}");
            for odd in ["%", "%4", "%zz", "%é"] {
                let url = format!("{url}{odd}");
                assert_eq!(read(&url).unwrap_err(), Why::Url, "{url}");
            }
        }
        let (_, jdbc) = read("jdbc:mysql://db/a+b%2Bc").unwrap();
        assert_eq!(jdbc.database, "a+b+c");
    }

    #[test]
    fn a_repeated_pgjdbc_parameter_is_its_last_and_mysqls_are_kept() {
        let query = "user=first&sslmode=require&user=reader&user";
        let (_, jdbc) = read(&format!("jdbc:postgresql://db/shop?{query}=last")).unwrap();
        assert_eq!(jdbc.user.as_deref(), Some("last"));
        assert_eq!(
            jdbc.params,
            vec![
                ("user".into(), "last".into()),
                ("sslmode".into(), "require".into())
            ]
        );
        assert_eq!(
            jdbc.replaced,
            vec![
                ("user".into(), "first".into()),
                ("user".into(), "reader".into())
            ]
        );
        let (_, jdbc) = read(&format!("jdbc:mysql://db/shop?{query}")).unwrap();
        assert_eq!((jdbc.params.len(), jdbc.user), (4, None));
        assert!(jdbc.replaced.is_empty());
    }

    #[test]
    fn a_pgjdbc_address_is_checked_after_what_replaces_it() {
        let at = |rest: &str| {
            read(&format!("jdbc:postgresql:{rest}")).map(|(_, jdbc)| (jdbc.host, jdbc.port))
        };
        for (rest, host, port) in [
            ("//db:bad/shop?port=6432", "db", Some(6432)),
            ("//db:bad/shop?port=worse&PGPORT=6432", "db", Some(6432)),
            ("//[::1]:bad/shop?port=6432", "::1", Some(6432)),
            ("//::/shop?host=db&port=1", "db", Some(1)),
            ("//a:1,b:2/shop?host=db&port=6432", "db", Some(6432)),
            ("//:6432/shop", "localhost", Some(6432)),
            ("///shop", "localhost", None),
            ("//", "localhost", None),
            ("//db/", "db", None),
        ] {
            assert_eq!(at(rest), Ok((host.to_owned(), port)), "{rest}");
        }
        for (rest, why) in [
            ("//db:bad/shop", Why::Port("bad".into())),
            ("//db:0/shop", Why::Port("0".into())),
            ("//db:5432/shop?port=bad", Why::Port("bad".into())),
            ("//db:bad/shop?host=other", Why::Port("bad".into())),
            // One host with two ports, and two hosts with one port.
            ("//a:1,b:2/shop?host=db", Why::SeveralHosts),
            ("//a:1,b:2/shop?port=6432", Why::SeveralHosts),
            ("//::1/shop", Why::Url),
            ("//[db]/shop", Why::Url),
            ("//db/a/b", Why::Url),
            ("/shop", Why::Url),
            // pgJDBC takes these as a host and a port: no user, and the
            // password is not shown as a port.
            ("//me:hunter2@db/shop", Why::Url),
            ("//me:hunter2@db/shop?port=6432", Why::Url),
        ] {
            assert_eq!(at(rest), Err(why), "{rest}");
        }
    }

    #[test]
    fn ways_tabletist_does_not_take_are_refused() {
        assert_eq!(
            read("jdbc:postgresql://a:5432,b:5432/db").unwrap_err(),
            Why::SeveralHosts
        );
        assert_eq!(
            read("jdbc:mysql:loadbalance://a,b/db").unwrap_err(),
            Why::Route("loadbalance".into())
        );
        assert_eq!(
            read("jdbc:oracle:thin:@db:1521:x").unwrap_err(),
            Why::Engine("oracle".into())
        );
        assert_eq!(read("postgresql://db/x").unwrap_err(), Why::Url);
    }

    #[test]
    fn a_sqlite_url_names_its_file() {
        let (driver, rest) = engine("jdbc:sqlite:/data/shop.db?foreign_keys=on").unwrap();
        assert_eq!(driver, Driver::Sqlite);
        assert_eq!(sqlite(rest).unwrap(), "/data/shop.db");
        assert_eq!(sqlite(":memory:").unwrap_err(), Why::Url);
        assert_eq!(sqlite("///data/shop.db").unwrap(), "/data/shop.db");
        assert_eq!(sqlite("//me:hunter2@host/x.db").unwrap_err(), Why::Url);
        assert_eq!(sqlite("/x.db?password=hunter2").unwrap(), "/x.db");
    }
}
