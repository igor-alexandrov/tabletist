//! A ClickHouse server's URL, read strictly: what cannot be used is
//! refused and never passed over. No refusal repeats any of the URL, since
//! a password typed wrong can stand anywhere in one.
//!
//! It is taken apart here and not by the `url` crate, which drops the port
//! a scheme starts with (`https://host:443` reads as no port), and reads a
//! host of a scheme it does not know as it is written.

use std::path::PathBuf;

use percent_encoding::percent_decode_str;

use super::{ConnectSpec, Driver, ParsedUrl, Secrets, TlsMode};
use crate::{Error, Result};

/// The schemes that name a ClickHouse server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scheme {
    /// `clickhouse://`: the TLS mode is as its port and parameters say.
    ClickHouse,
    /// `http://`: no TLS, and nothing in the URL may say otherwise.
    Http,
    /// `https://`: `verify-full`, and nothing in the URL may lower it.
    Https,
}

impl Scheme {
    /// The scheme of `url` and what follows its colon, where it is one of
    /// these.
    pub(super) fn of(url: &str) -> Option<(Self, &str)> {
        let (scheme, rest) = url.split_once(':')?;
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "clickhouse" => Self::ClickHouse,
            "http" => Self::Http,
            "https" => Self::Https,
            _ => return None,
        };
        Some((scheme, rest))
    }

    /// The one TLS mode the scheme stands for, where it stands for one.
    fn tls(self) -> Option<TlsMode> {
        match self {
            Self::ClickHouse => None,
            Self::Http => Some(TlsMode::Disable),
            Self::Https => Some(TlsMode::VerifyFull),
        }
    }
}

fn refused(why: &str) -> Error {
    Error::InvalidSpec(why.into())
}

/// Percent-decodes `text` once. A `%` that starts no escape and bytes that
/// are no UTF-8 are refused, where decoding loosely would make another
/// name or password of them, and so is a control character, which the
/// request's headers could not carry.
fn decoded(text: &str) -> Result<String> {
    let bytes = text.as_bytes();
    for (at, _) in text.match_indices('%') {
        let escape = bytes.get(at + 1..at + 3);
        if !escape.is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)) {
            return Err(refused(
                "the URL has a % that starts no escape; write a % itself as %25",
            ));
        }
    }
    let text = percent_decode_str(text)
        .decode_utf8()
        .map_err(|_| refused("the URL has an escape that is not UTF-8 text"))?;
    if text.chars().any(char::is_control) {
        return Err(refused("the URL has a control character"));
    }
    Ok(text.into_owned())
}

/// The host and the port of `text`, `host[:port]`: an IPv6 address stands
/// in brackets there, and without them in the spec. A name in other
/// letters is taken as DNS and certificates have it (`xn--…`).
fn host_and_port(text: &str) -> Result<(String, Option<u16>)> {
    let (host, port) = match text.strip_prefix('[') {
        Some(rest) => {
            let (address, after) = rest
                .split_once(']')
                .ok_or_else(|| refused("the URL's IPv6 address has no closing bracket"))?;
            let port = match after.strip_prefix(':') {
                Some(port) => Some(port),
                None if after.is_empty() => None,
                None => return Err(refused("the URL has text after its IPv6 address")),
            };
            let address: std::net::Ipv6Addr = address
                .parse()
                .map_err(|_| refused("the URL's host is not an IPv6 address"))?;
            (address.to_string(), port)
        }
        None => {
            let (host, port) = match text.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (text, None),
            };
            if host.is_empty() {
                return Err(refused("the URL names no host"));
            }
            let host =
                url::Host::parse(host).map_err(|_| refused("the URL's host is not a host name"))?;
            (host.to_string(), port)
        }
    };
    let port = match port {
        // `parse` alone would take a sign.
        Some(port) if port.bytes().all(|byte| byte.is_ascii_digit()) => match port.parse() {
            Ok(0) | Err(_) => return Err(refused("the URL's port is not from 1 to 65535")),
            Ok(port) => Some(port),
        },
        Some(_) => return Err(refused("the URL's port is not a number")),
        None => None,
    };
    Ok((host, port))
}

/// The TLS settings a URL's parameters name.
#[derive(Default)]
struct Named {
    tls: Option<TlsMode>,
    ca_file: Option<PathBuf>,
}

/// Reads `sslmode` and `sslrootcert` under each spelling the other
/// servers' URLs have. Any other parameter is refused: a setting passed
/// over would be taken as one that holds.
fn parameters(query: &str) -> Result<Named> {
    let mut named = Named::default();
    if query.is_empty() {
        return Ok(named);
    }
    for pair in query.split('&') {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| refused("the URL has a parameter without a value"))?;
        let value = decoded(value)?;
        match decoded(key)?.as_str() {
            "sslmode" | "ssl-mode" | "ssl_mode" => {
                let mode = TlsMode::parse(&value).ok_or_else(|| {
                    refused(
                        "the URL's sslmode is none of disable, prefer, require, verify-ca \
                         and verify-full",
                    )
                })?;
                if named.tls.replace(mode).is_some() {
                    return Err(refused("the URL sets its TLS mode more than once"));
                }
            }
            "sslrootcert" | "ssl-ca" => {
                if value.is_empty() {
                    return Err(refused("the URL's sslrootcert names no file"));
                }
                if named.ca_file.replace(value.into()).is_some() {
                    return Err(refused("the URL sets its CA file more than once"));
                }
            }
            _ => {
                return Err(refused(
                    "the URL has a parameter a ClickHouse connection does not take; it takes \
                     sslmode and sslrootcert",
                ));
            }
        }
    }
    Ok(named)
}

/// Reads what follows the scheme's colon:
/// `//[user[:password]@]host[:port][/database][?parameters]`.
pub(super) fn parse(scheme: Scheme, rest: &str) -> Result<ParsedUrl> {
    let rest = rest
        .strip_prefix("//")
        .ok_or_else(|| refused("a ClickHouse URL has // after its scheme"))?;
    // Browsers read a backslash as a slash and drop some of the blanks:
    // the host would not be the one a person reads.
    if rest.contains(|c: char| c == '\\' || c.is_whitespace() || c.is_control()) {
        return Err(refused(
            "the URL has a blank or a backslash; write a blank as %20 and a backslash as %5C",
        ));
    }
    // Most likely a password's: a `#` would end the URL there.
    if rest.contains('#') {
        return Err(refused("the URL has a #; write it as %23"));
    }
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    // A second `@`, or one after the host, is a password's too, and would
    // make a host of a part of it.
    if after.contains('@') || authority.matches('@').count() > 1 {
        return Err(refused(
            "the URL has an @ that does not come before its host; write it as %40, and a / or \
             ? of a password as %2F or %3F",
        ));
    }
    let (login, server) = match authority.split_once('@') {
        Some((login, server)) => (login, server),
        None => ("", authority),
    };
    let (user, password) = match login.split_once(':') {
        Some((user, password)) => (user, Some(decoded(password)?)),
        None => (login, None),
    };
    let (host, port) = host_and_port(server)?;
    let (path, query) = match after.split_once('?') {
        Some((path, query)) => (path, query),
        None => (after, ""),
    };
    let database = path.strip_prefix('/').unwrap_or(path);
    if database.contains('/') {
        return Err(refused(
            "the URL names more than a database after its host; write a / in a name as %2F",
        ));
    }
    let named = parameters(query)?;
    let tls = match (scheme.tls(), named.tls) {
        (Some(means), Some(named)) if means != named => {
            return Err(refused(match scheme {
                Scheme::Https => {
                    "https:// is sslmode=verify-full, and the URL sets another; use \
                     clickhouse:// to choose the mode"
                }
                Scheme::Http | Scheme::ClickHouse => {
                    "http:// is sslmode=disable, and the URL sets another; use clickhouse:// \
                     to choose the mode"
                }
            }));
        }
        (means, named) => means.or(named),
    };
    let (tls, port) = ConnectSpec::clickhouse_tls_and_port(tls, port);
    match (tls, &named.ca_file) {
        (TlsMode::Disable | TlsMode::Prefer, Some(_)) => {
            return Err(refused(
                "the URL names a CA file, and its TLS mode checks no certificate; add \
                 sslmode=verify-full",
            ));
        }
        (TlsMode::VerifyCa, None) => {
            return Err(refused(
                "verify-ca needs a CA file; use verify-full to use the system certificates",
            ));
        }
        (TlsMode::Disable | TlsMode::Prefer, None)
        | (TlsMode::VerifyCa, Some(_))
        | (TlsMode::Require | TlsMode::VerifyFull, _) => {}
    }
    Ok(ParsedUrl {
        // The mode follows the scheme and the port where no parameter
        // names it, so the URL always says it.
        names_tls: true,
        names_channel_binding: false,
        names_ca_file: named.ca_file.is_some(),
        spec: ConnectSpec {
            driver: Driver::ClickHouse,
            host,
            port,
            user: decoded(user)?,
            database: decoded(database)?,
            tls,
            ca_file: named.ca_file,
            ..ConnectSpec::default()
        },
        secrets: Secrets {
            password,
            ..Secrets::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(url: &str) -> ParsedUrl {
        match ParsedUrl::import(url) {
            Ok(parsed) => parsed,
            Err(error) => panic!("{url}: {error}"),
        }
    }

    fn why(url: &str) -> String {
        match ParsedUrl::import(url) {
            Ok(parsed) => panic!("{url} was read as {:?}", parsed.spec),
            Err(Error::InvalidSpec(why)) => why,
            Err(other) => panic!("{url}: {other:?}"),
        }
    }

    #[test]
    fn a_url_without_a_mode_takes_it_from_its_scheme_and_its_port() {
        use TlsMode::{Disable, Prefer, Require, VerifyCa, VerifyFull};
        for (url, tls, port) in [
            ("clickhouse://ch", Disable, 8123),
            ("clickhouse://ch:8123", Disable, 8123),
            ("clickhouse://ch:8443", VerifyFull, 8443),
            ("clickhouse://ch:9000", Disable, 9000),
            ("clickhouse://ch:443", Disable, 443),
            ("clickhouse://ch?sslmode=disable", Disable, 8123),
            ("clickhouse://ch?sslmode=prefer", Prefer, 8123),
            ("clickhouse://ch?sslmode=require", Require, 8443),
            ("clickhouse://ch?sslmode=verify-full", VerifyFull, 8443),
            (
                "clickhouse://ch?sslmode=verify-ca&sslrootcert=/ca.pem",
                VerifyCa,
                8443,
            ),
            // What is written holds, whatever goes with it by default.
            ("clickhouse://ch:8443?sslmode=disable", Disable, 8443),
            ("clickhouse://ch:8443?sslmode=prefer", Prefer, 8443),
            ("clickhouse://ch:8123?sslmode=verify-full", VerifyFull, 8123),
            ("http://ch", Disable, 8123),
            ("https://ch", VerifyFull, 8443),
            // Ports a browser would leave out.
            ("http://ch:80", Disable, 80),
            ("https://ch:443", VerifyFull, 443),
            ("http://ch:8443", Disable, 8443),
            ("https://ch:8123", VerifyFull, 8123),
            ("http://ch?sslmode=disable", Disable, 8123),
            ("https://ch?ssl-mode=VERIFY_IDENTITY", VerifyFull, 8443),
            ("HTTPS://ch", VerifyFull, 8443),
            ("ClickHouse://ch", Disable, 8123),
        ] {
            let parsed = read(url);
            let spec = &parsed.spec;
            assert_eq!(spec.driver, Driver::ClickHouse, "{url}");
            assert_eq!((spec.tls, spec.port), (tls, port), "{url}");
            assert_eq!(spec.host, "ch", "{url}");
            assert!(parsed.names_tls, "{url}");
            assert!(spec.ssh.is_none(), "{url}");
        }
    }

    #[test]
    fn a_scheme_and_a_mode_that_disagree_are_refused() {
        for mode in ["prefer", "require", "verify-ca", "verify-full"] {
            let said = why(&format!("http://ch?sslmode={mode}"));
            assert!(said.starts_with("http:// is sslmode=disable"), "{said}");
        }
        for mode in ["disable", "prefer", "require", "verify-ca"] {
            let said = why(&format!("https://ch:8443?ssl_mode={mode}"));
            assert!(
                said.starts_with("https:// is sslmode=verify-full"),
                "{said}"
            );
        }
    }

    #[test]
    fn a_ca_file_goes_with_a_mode_that_checks_it() {
        for url in [
            "clickhouse://ch?sslmode=require&sslrootcert=/etc/ssl/c%2B%2B%20ca+1.pem",
            "clickhouse://ch:8443?ssl-ca=/etc/ssl/c%2B%2B%20ca+1.pem",
            "https://ch?sslrootcert=/etc/ssl/c%2B%2B%20ca+1.pem",
        ] {
            let parsed = read(url);
            assert!(parsed.names_ca_file, "{url}");
            // A `+` is itself: only a form's text has it for a blank.
            assert_eq!(
                parsed.spec.ca_file,
                Some("/etc/ssl/c++ ca+1.pem".into()),
                "{url}"
            );
        }
        assert!(!read("https://ch").names_ca_file);
        for url in [
            "clickhouse://ch?sslrootcert=/ca.pem",
            "clickhouse://ch?sslmode=prefer&sslrootcert=/ca.pem",
            "http://ch?ssl-ca=/ca.pem",
        ] {
            assert!(why(url).contains("checks no certificate"), "{url}");
        }
        assert!(why("clickhouse://ch?sslmode=verify-ca").contains("needs a CA file"));
    }

    #[test]
    fn a_login_and_a_database_are_decoded_once() {
        let parsed = read("clickhouse://re%40der:p%2540%3A%2F%3F%23:%25+w@ch/book%2Fshop%3F");
        assert_eq!(parsed.spec.user, "re@der");
        assert_eq!(
            parsed.secrets.password.as_deref(),
            Some("p%40:/?#:%+w"),
            "%2540 is the text %40, and not @"
        );
        assert_eq!(parsed.spec.database, "book/shop?");
        let parsed = read("https://читатель:пароль%20ключ@ch/книги");
        assert_eq!(parsed.spec.user, "читатель");
        assert_eq!(parsed.secrets.password.as_deref(), Some("пароль ключ"));
        assert_eq!(parsed.spec.database, "книги");
    }

    /// No password named and an empty one are told apart, as is no user.
    #[test]
    fn a_missing_password_is_not_an_empty_one() {
        for (url, user, password) in [
            ("clickhouse://ch", "", None),
            ("clickhouse://@ch", "", None),
            ("clickhouse://reader@ch", "reader", None),
            ("clickhouse://reader:@ch", "reader", Some("")),
            ("clickhouse://:secret@ch", "", Some("secret")),
        ] {
            let parsed = read(url);
            assert_eq!(parsed.spec.user, user, "{url}");
            assert_eq!(parsed.secrets.password.as_deref(), password, "{url}");
            assert_eq!(parsed.secrets.ssh_password, None, "{url}");
        }
    }

    #[test]
    fn a_database_may_be_left_out() {
        for url in [
            "clickhouse://ch",
            "clickhouse://ch/",
            "clickhouse://ch?",
            "clickhouse://ch/?sslmode=disable",
            "https://ch:443/",
        ] {
            assert_eq!(read(url).spec.database, "", "{url}");
        }
        assert_eq!(
            read("clickhouse://ch/bookshop?sslmode=prefer")
                .spec
                .database,
            "bookshop"
        );
    }

    #[test]
    fn a_host_is_an_address_or_a_name_as_dns_has_it() {
        for (url, host, port) in [
            ("clickhouse://[::1]", "::1", 8123),
            ("https://[2001:db8::1]:443/bookshop", "2001:db8::1", 443),
            ("clickhouse://reader:p@[::1]:9001", "::1", 9001),
            ("clickhouse://127.0.0.1:8123", "127.0.0.1", 8123),
            ("clickhouse://CH.Example.com", "ch.example.com", 8123),
            ("clickhouse://bücher.example", "xn--bcher-kva.example", 8123),
            ("https://b%C3%BCcher.example", "xn--bcher-kva.example", 8443),
        ] {
            let spec = read(url).spec;
            assert_eq!((spec.host.as_str(), spec.port), (host, port), "{url}");
        }
    }

    /// Each says what is wrong and nothing of what was typed.
    #[test]
    fn what_cannot_be_used_is_refused_and_not_repeated() {
        for url in [
            // The shape.
            "clickhouse:PRIVATE",
            "clickhouse:/PRIVATE",
            "https:PRIVATE@ch",
            "clickhouse://",
            "clickhouse:///PRIVATE",
            "clickhouse://PRIVATE@",
            "clickhouse://PRIVATE@:8123",
            "clickhouse://ch/PRIVATE/more",
            "clickhouse://ch//PRIVATE",
            "clickhouse://ch/PRIVATE/",
            "clickhouse://ch/PRIVATE#part",
            "clickhouse://ch\\PRIVATE",
            "clickhouse://ch /PRIVATE",
            "clickhouse://ch/PRI\tVATE",
            "clickhouse://ch/PRI\nVATE",
            // A password whose own characters were not escaped.
            "clickhouse://reader:PRIVATE@x@ch",
            "clickhouse://reader:12/PRIVATE@ch",
            "clickhouse://reader:12?PRIVATE@ch",
            "clickhouse://reader:PRIVATE#1@ch",
            "clickhouse://reader:PRIVATE%@ch",
            "clickhouse://reader:PRIVATE%4@ch",
            "clickhouse://reader:PRIVATE%zz@ch",
            "clickhouse://reader:PRIVATE%+1@ch",
            "clickhouse://reader:PRIVATE%é@ch",
            "clickhouse://reader:PRIVATE%ff@ch",
            "clickhouse://reader:PRIVATE%0D%0AX-Other:1@ch",
            "clickhouse://PRIVATE%00@ch",
            "clickhouse://ch/PRIVATE%0A",
            // The host and the port.
            "clickhouse://reader:PRIVATE@c<h",
            "clickhouse://PRIVATE%2540",
            "clickhouse://PRIVATE%2Fch",
            "clickhouse://ch:PRIVATE",
            "clickhouse://ch:",
            "clickhouse://ch:0",
            "clickhouse://ch:+8123",
            "clickhouse://ch:65536",
            "clickhouse://ch:8123:PRIVATE",
            "clickhouse://::1",
            "clickhouse://[::1",
            "clickhouse://[PRIVATE]",
            "clickhouse://[::1]PRIVATE",
            "clickhouse://[::1]:",
            "clickhouse://[fe80::1%25eth0]",
            // The parameters.
            "clickhouse://ch?PRIVATE",
            "clickhouse://ch?PRIVATE=1",
            "clickhouse://ch?password=PRIVATE",
            "clickhouse://ch?user=PRIVATE",
            "clickhouse://ch?database=PRIVATE",
            "clickhouse://ch?secure=true",
            "clickhouse://ch?ssl=true",
            "clickhouse://ch?SSLMODE=disable",
            "clickhouse://ch?sslmode",
            "clickhouse://ch?sslmode=",
            "clickhouse://ch?sslmode=PRIVATE",
            "clickhouse://ch?sslmode=disable&",
            "clickhouse://ch?&sslmode=disable",
            "clickhouse://ch?sslmode=prefer?PRIVATE",
            "clickhouse://ch:8443?sslrootcert=",
            "clickhouse://ch:8443?sslrootcert=PRIVATE%zz",
        ] {
            let said = why(url);
            assert!(!said.contains("PRIVATE"), "{url}: {said}");
            assert!(!said.contains("reader"), "{url}: {said}");
        }
    }

    #[test]
    fn a_setting_named_twice_is_refused_under_any_spelling() {
        for query in [
            "sslmode=disable&sslmode=disable",
            "sslmode=require&ssl-mode=verify-full",
            "ssl_mode=prefer&ssl%6Dode=disable",
        ] {
            let said = why(&format!("clickhouse://ch?{query}"));
            assert!(said.contains("TLS mode more than once"), "{query}: {said}");
        }
        let said = why("https://ch?sslrootcert=/a.pem&ssl-ca=/b.pem");
        assert!(said.contains("CA file more than once"), "{said}");
    }

    /// `http` and `https` name every kind of server: only a URL a person
    /// gives as a connection's may be read as ClickHouse's.
    #[test]
    fn a_web_address_is_a_connection_only_where_one_is_imported() {
        for url in [
            "http://ch:8123/bookshop",
            "https://reader:PRIVATE@ch",
            "HTTPS://ch",
        ] {
            let said = ParsedUrl::parse(url).unwrap_err().to_string();
            assert!(!said.contains("PRIVATE"), "{said}");
            assert!(ConnectSpec::from_url(url).is_err(), "{url}");
            assert!(ParsedUrl::import(url).is_ok(), "{url}");
            assert!(
                ParsedUrl::import(&format!("redis-cli -u {url}")).is_err(),
                "{url}"
            );
        }
        // Its own scheme is read by both, and the other engines' too.
        for url in [
            "clickhouse://reader:s@ch:8443/bookshop",
            "postgres://ada:s@db/shop?sslmode=require",
            "mysql://ada@db:3307/shop",
            "rediss://cache/2",
            "sqlite:/data/shop.db",
            "bigquery:bookshop",
        ] {
            let (parsed, imported) = (ParsedUrl::parse(url).unwrap(), read(url));
            assert_eq!(parsed.spec, imported.spec, "{url}");
            assert!(parsed.secrets == imported.secrets, "{url}");
        }
    }

    #[test]
    fn what_was_read_prints_no_password() {
        let printed = format!("{:?}", read("clickhouse://reader:PRIVATE@ch/bookshop"));
        assert!(!printed.contains("PRIVATE"), "{printed}");
    }
}
