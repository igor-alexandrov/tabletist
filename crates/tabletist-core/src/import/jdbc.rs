//! JDBC URLs as DBeaver keeps them: `jdbc:postgresql://host:port/db?…`,
//! `jdbc:postgresql:db`, `jdbc:mysql://…`, `jdbc:mariadb://…` and
//! `jdbc:sqlite:path`. Several hosts, and MySQL's load-balancing and
//! replication URLs, are ways in Tabletist does not take.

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
    /// The query's parameters, in order, each as its driver reads it.
    pub params: Vec<(String, String)>,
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
    let Some(after) = rest.strip_prefix("//") else {
        // `jdbc:mysql:loadbalance://…`, `jdbc:mysql:replication://…`.
        if let Some((kind, _)) = rest.split_once("://") {
            return Err(Why::Route(kind.to_owned()));
        }
        // `jdbc:postgresql:bookshop`: the database on localhost.
        return match driver {
            Driver::Postgres => {
                let (database, query) = rest.split_once('?').unwrap_or((rest, ""));
                Ok(Jdbc {
                    host: "localhost".into(),
                    database: decode(database),
                    params: postgres_params(query),
                    ..Jdbc::default()
                })
            }
            Driver::MySql | Driver::Sqlite | Driver::BigQuery | Driver::Redis | Driver::Files => {
                Err(Why::Url)
            }
        };
    };
    let authority = after.split(['/', '?']).next().unwrap_or("");
    if authority.contains(',') {
        return Err(Why::SeveralHosts);
    }
    let parsed = url::Url::parse(&format!("jdbc://{after}")).map_err(|_| Why::Url)?;
    let params = match driver {
        Driver::Postgres => postgres_params(after.split_once('?').map_or("", |(_, query)| query)),
        Driver::MySql | Driver::Sqlite | Driver::BigQuery | Driver::Redis | Driver::Files => {
            params(parsed.query().unwrap_or(""))
        }
    };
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
        params,
    })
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

/// pgJDBC's: a name is taken as written, and only a value is decoded, so
/// `%68ost` is not its `host`.
fn postgres_params(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|token| !token.is_empty())
        .map(|token| {
            let (key, value) = token.split_once('=').unwrap_or((token, ""));
            (key.to_owned(), decode(&value.replace('+', " ")))
        })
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
            ("host".to_owned(), "c=d#e".to_owned()),
            ("ssl".to_owned(), String::new()),
        ];
        let query = "%68ost=a+b&&host=c%3Dd#e&ssl";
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
