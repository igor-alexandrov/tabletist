//! The keys of a Redis connection through the service, read by real
//! commands from a `redis-server` each test starts on a port of its own.
//! Without the binary (`TABLETIST_TEST_REDIS_SERVER`) each says "skipped"
//! and passes, as the other Redis tests do.

use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use tabletist_core::connections::{ConnectionId, SavedConnection};
use tabletist_core::env::Environment;
use tabletist_db::fixtures::redis_server::TestServer;
use tabletist_db::redis::restricted::PROGRAM_READS;

use crate::place::{Place, SHOP, Said};

const CACHE: &str = "Cache · dev";

/// In every key and value outside the grant, and in those read: no log may
/// hold it.
const SECRET: &str = "PRIVATE-redis-7f3a";

/// A place that serves the Bookshop, and the keys under `session:` and
/// `cart:` of a server of its own, approved.
struct Cached {
    place: Place,
    server: TestServer,
}

impl Cached {
    fn new() -> Option<Self> {
        let Some(server) = TestServer::start(&[]) else {
            eprintln!("skipped: no redis-server");
            return None;
        };
        for words in [
            &["SET", "session:1", SECRET, "EX", "600"][..],
            &["SET", "session:2", "two"],
            &["HSET", "cart:9", "book", "Momo"],
            &["SET", "staff:1", SECRET],
        ] {
            server.send(words).unwrap();
        }
        // As a user with no more rights than programs' reads need.
        let rights = PROGRAM_READS
            .iter()
            .map(|name| format!("+{}", name.to_lowercase()));
        let mut rule: Vec<String> = ["ACL", "SETUSER", "reader", "reset", "on", "nopass", "~*"]
            .map(Into::into)
            .into();
        rule.extend(rights);
        let rule: Vec<&str> = rule.iter().map(String::as_str).collect();
        server.send(&rule).unwrap();
        let cached = Self {
            place: Place::unapproved(),
            server,
        };
        let all = cached.connections(&["session:", "cart:"]);
        cached.place.save(&all);
        cached.place.approve_all(&all);
        Some(cached)
    }

    /// The Bookshop's connections, and the cache that asks for the names
    /// and values under `prefixes`: for nothing, where there is none.
    fn connections(&self, prefixes: &[&str]) -> Vec<SavedConnection> {
        let mut all = self.place.connections();
        let mut cache = all[0].clone();
        cache.id = ConnectionId("cache".into());
        cache.name = "Cache".into();
        cache.environment = Environment::Dev;
        cache.read_only = Some(true);
        cache.spec = tabletist_db::ConnectSpec::redis("127.0.0.1", self.server.port);
        cache.spec.user = "reader".into();
        cache.agents = Default::default();
        cache.agents.keys = (!prefixes.is_empty()).then(|| {
            serde_json::from_value(json!({
                "access": "values",
                "prefixes": prefixes,
                "limits": {
                    "keys": 100, "elements": 50, "bytes": 1024, "steps": 100,
                    "timeout_secs": 10,
                },
            }))
            .unwrap()
        });
        all.push(cache);
        all
    }

    fn ask(&self, words: &[&str]) -> Said {
        self.place.run(&[words, &["--format", "json"]].concat())
    }

    /// The names a listing gives, sorted.
    fn names(&self) -> Vec<String> {
        let page = self.ask(&["keys", CACHE]).json();
        let keys = page["keys"].as_array().unwrap_or_else(|| panic!("{page}"));
        let name = |key: &Json| {
            let text = key.as_str().or_else(|| key["key"].as_str());
            text.unwrap_or_else(|| panic!("{page}")).to_owned()
        };
        let mut names: Vec<String> = keys.iter().map(name).collect();
        names.sort();
        names
    }

    /// Nothing the service wrote in its folders holds a key's name or value.
    fn wrote_none(&self) {
        let mut folders = vec![self.place.root().to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file() {
                    let bytes = std::fs::read(entry.path()).unwrap_or_default();
                    for word in [SECRET, "session:1", "staff:1"] {
                        let found = bytes
                            .windows(word.len())
                            .any(|part| part == word.as_bytes());
                        assert!(!found, "{word} in {:?}", entry.path());
                    }
                }
            }
        }
    }
}

#[test]
fn keys_are_read_with_no_window_and_no_more_than_was_confirmed() {
    let Some(cached) = Cached::new() else { return };
    let place = &cached.place;
    place.start().json();

    let listed = cached.ask(&["connections"]).json();
    assert!(listed.to_string().contains(CACHE), "{listed}");
    assert_eq!(cached.names(), ["cart:9", "session:1", "session:2"]);
    let shown = cached.ask(&["inspect", CACHE, "session:1"]).json();
    assert!(shown.to_string().contains(SECRET), "{shown}");
    let ttl = cached.ask(&["ttl", CACHE, "session:1"]).json();
    assert!(ttl.to_string().contains("expiring"), "{ttl}");

    let outside = cached.ask(&["inspect", CACHE, "staff:1"]);
    assert_eq!(outside.refusal(), "key_not_allowed");
    assert!(!outside.stderr.contains("PRIVATE"), "{outside:?}");
    // No SQL there, and no key of a database.
    assert_eq!(place.query(CACHE, "SELECT 1").refusal(), "keys_only");
    assert_ne!(cached.ask(&["keys", SHOP]).code, 0);
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);

    place.stop().json();
    assert_eq!(place.prompts(), 0);
    cached.wrote_none();
}

/// What the file takes away holds from the next call on, ends a listing
/// that waits to go on, and does not come back with the file, not after a
/// restart either.
#[test]
fn keys_the_file_takes_away_stay_away() {
    let Some(cached) = Cached::new() else { return };
    let place = &cached.place;
    place.start().json();
    let page = cached.ask(&["keys", CACHE, "--limit", "1"]).json();
    let token = page["continuation"]
        .as_str()
        .unwrap_or_else(|| panic!("{page}"));

    place.save(&cached.connections(&["cart:"]));
    let gone = cached.ask(&["keys", CACHE, "--continue", token]);
    assert_eq!(gone.refusal(), "unknown_continuation");
    assert_eq!(cached.names(), ["cart:9"]);
    let refused = cached.ask(&["inspect", CACHE, "session:1"]);
    assert_eq!(refused.refusal(), "key_not_allowed");

    place.save(&cached.connections(&["session:", "cart:"]));
    assert_eq!(cached.names(), ["cart:9"]);
    place.stop().json();
    place.start().json();
    assert_eq!(cached.names(), ["cart:9"]);

    place.save(&cached.connections(&[]));
    assert_eq!(cached.ask(&["keys", CACHE]).refusal(), "unknown_connection");
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    assert_eq!(place.prompts(), 0);
}

/// The keyring is locked since: the next call reads nothing, and what was
/// approved serves again once it answers.
#[test]
fn keys_are_not_read_on_an_approval_nobody_can_check() {
    let Some(cached) = Cached::new() else { return };
    let place = &cached.place;
    place.start().json();
    assert_eq!(cached.ask(&["ttl", CACHE, "session:2"]).code, 0);
    place.keyring("locked", true);
    let refused = cached.ask(&["ttl", CACHE, "session:2"]);
    assert_ne!(refused.code, 0, "{refused:?}");
    assert_eq!(refused.stdout, "");
    place.keyring("locked", false);
    let begun = Instant::now();
    while cached.ask(&["ttl", CACHE, "session:2"]).code != 0 {
        assert!(begun.elapsed() < Duration::from_secs(40));
        // Asking how it is has it look again.
        place.status();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(place.prompts(), 0);
}
