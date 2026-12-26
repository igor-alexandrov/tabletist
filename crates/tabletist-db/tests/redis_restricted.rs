//! What programs read of Redis, against a `redis-server` each test starts,
//! as a user with the least rights the pages say are needed. Without the
//! binary each test prints "skipped" and passes.

#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::time::Duration;

use tabletist_db::fixtures::redis_server::{TestServer, encode};
use tabletist_db::redis::KeyType;
use tabletist_db::redis::restricted::{
    Bounds, Content, Inspected, MAX_KEY_BYTES, MAX_SCAN_BYTES, Omitted, PROGRAM_READS, Preview,
    ReadError, Reader, Ttl,
};
use tabletist_db::redis::scope::{Pattern, Prefix, Prefixes, Scope, ScopedKey, scan_literal};
use tabletist_db::{ConnectSpec, HostKeys, Secrets};
use tokio::time::Instant;

const PASSWORD: &str = "pw";

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

fn scope(prefixes: &[&[u8]]) -> Scope {
    let prefixes = prefixes
        .iter()
        .map(|prefix| Prefix::new(prefix.to_vec()).unwrap())
        .collect();
    Scope::new(Prefixes::new(prefixes).unwrap())
}

fn args(words: &[&[u8]]) -> Vec<Vec<u8>> {
    words.iter().map(|word| word.to_vec()).collect()
}

fn seed(server: &TestServer, commands: &[&[&[u8]]]) {
    let commands: Vec<_> = commands.iter().map(|words| args(words)).collect();
    for reply in server.send_all(None, &commands).unwrap() {
        reply.unwrap();
    }
}

/// A user who may send what programs' reads are made of, on the keys that
/// `keys` match, and nothing else.
fn least_user(server: &TestServer, keys: &str) {
    let mut rule = vec!["ACL", "SETUSER", "reader", "reset", "on", ">pw", keys];
    let rights: Vec<String> = PROGRAM_READS
        .iter()
        .map(|name| format!("+{}", name.to_lowercase()))
        .collect();
    rule.extend(rights.iter().map(String::as_str));
    server.send(&rule).unwrap();
}

fn spec(server: &TestServer, database: u32) -> ConnectSpec {
    let mut spec = ConnectSpec::redis("127.0.0.1", server.port);
    spec.user = "reader".into();
    spec.redis.as_mut().unwrap().database = database;
    spec
}

fn secrets(password: &str) -> Secrets {
    Secrets {
        password: Some(password.into()),
        ..Secrets::default()
    }
}

async fn open(server: &TestServer, database: u32, scope: Scope) -> Result<Reader, ReadError> {
    Reader::connect(
        &spec(server, database),
        &secrets(PASSWORD),
        &HostKeys::default(),
        scope,
        soon(),
    )
    .await
}

/// Every name under `literal`, a step of 10 at a time, sorted.
async fn names(reader: &mut Reader, literal: &[u8]) -> Vec<Vec<u8>> {
    let mut found = std::collections::BTreeSet::new();
    let mut cursor = 0;
    for _ in 0..10_000 {
        let step = reader.scan(literal, None, cursor, 10).await.unwrap();
        let next = step.next;
        found.extend(step.keys.iter().map(|key| key.bytes().to_vec()));
        if next == 0 {
            return found.into_iter().collect();
        }
        cursor = next;
    }
    panic!("the scan does not end");
}

fn admitted(scope: &Scope, key: &[u8]) -> ScopedKey {
    scope.admit(key.to_vec()).unwrap()
}

const SOME: Option<Bounds> = Some(Bounds {
    elements: 10,
    bytes: 1000,
});

fn found(inspected: Inspected) -> (KeyType, Option<u64>, Ttl, Result<Preview, Omitted>) {
    match inspected {
        Inspected::Found {
            kind,
            length,
            ttl,
            preview,
        } => (kind, length, ttl, preview),
        Inspected::Missing => panic!("the key is there"),
    }
}

#[tokio::test]
async fn a_least_user_reads_names_expiry_and_values_on_its_own_database() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    seed(
        &server,
        &[
            &[b"SET", b"app:zero", b"0"],
            &[b"SELECT", b"2"],
            &[b"SET", b"app:two", b"2"],
            &[b"SET", b"secret:PRIVATE-7f3a", b"hidden"],
        ],
    );
    least_user(&server, "~app:*");
    for (database, name) in [(0, b"app:zero".as_slice()), (2, b"app:two")] {
        let scope = scope(&[b"app:"]);
        let mut reader = open(&server, database, scope.clone()).await.unwrap();
        assert_eq!(names(&mut reader, b"app:").await, [name]);
        let key = admitted(&scope, name);
        assert_eq!(reader.ttl(&key).await, Ok(Ttl::Persistent));
        let (kind, length, ttl, preview) = found(reader.inspect(&key, SOME).await.unwrap());
        assert_eq!(
            (kind, length, ttl),
            (KeyType::String, Some(1), Ttl::Persistent)
        );
        assert!(preview.unwrap().whole);
        // The other database's key is not there.
        let other = admitted(
            &scope,
            if database == 0 {
                b"app:two"
            } else {
                b"app:zero"
            },
        );
        assert_eq!(reader.ttl(&other).await, Ok(Ttl::Missing));
        assert_eq!(reader.inspect(&other, SOME).await, Ok(Inspected::Missing));
        assert!(!format!("{reader:?}").contains("app"));
    }
}

#[tokio::test]
async fn names_outside_the_scope_never_leave_the_reader() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    server.seed_many(0, 300);
    seed(
        &server,
        &[
            &[b"SET", b"secret:PRIVATE-7f3a", b"x"],
            &[b"SET", b"app:1", b"x"],
            &[b"SET", b"app:12", b"x"],
            &[b"SET", b"app:2", b"x"],
            &[b"SET", b"App:1", b"x"],
            &[b"SET", b"xapp:1", b"x"],
        ],
    );
    // The user's key patterns do not hold SCAN: Redis itself gives a name
    // its user may not read.
    least_user(&server, "~app:*");
    let seen = server
        .send_all(
            None,
            &[
                args(&[b"AUTH", b"reader", b"pw"]),
                args(&[b"SCAN", b"0", b"COUNT", b"1000"]),
            ],
        )
        .unwrap();
    assert!(seen[1].as_ref().unwrap().contains("secret:PRIVATE-7f3a"));
    let mut reader = open(&server, 0, scope(&[b"app:"])).await.unwrap();
    assert_eq!(
        names(&mut reader, b"app:").await,
        [b"app:1".as_slice(), b"app:12", b"app:2"]
    );
    // A pattern's own beginning narrows what is asked.
    let pattern = Pattern::parse(b"app:1*").unwrap();
    let prefix = Prefix::new(b"app:".to_vec()).unwrap();
    let literal = scan_literal(&prefix, Some(&pattern)).unwrap();
    assert_eq!(
        names(&mut reader, &literal).await,
        [b"app:1".as_slice(), b"app:12"]
    );
    assert_eq!(
        reader.scan(b"", None, 0, 10).await,
        Err(ReadError::OutOfScope),
        "not the whole database"
    );
}

#[tokio::test]
async fn a_prefix_is_its_bytes_whatever_they_mean_to_a_pattern() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    // Each prefix, and names it would match were it read as a pattern.
    let cases: [(&[u8], &[&[u8]]); 9] = [
        (b"a*b:", &[b"aXb:1", b"ab:1"]),
        (b"a?:", &[b"aX:1"]),
        (b"a[1]:", &[b"a1:1"]),
        (b"a[^x]:", &[b"ay:1"]),
        (b"a^-]:", &[b"a^:1", b"a-]:1"]),
        (b"a\\b:", &[b"ab:2"]),
        (b"a\\*:", &[b"a*:1"]),
        (b"\xff\x00\r\n:", &[b"\xfe\x00\r\n:1", b"\xff:1"]),
        ("\u{e9}:".as_bytes(), &["e\u{301}:1".as_bytes()]),
    ];
    let mut commands = Vec::new();
    for (prefix, near) in cases {
        for name in near.iter().map(|name| name.to_vec()).chain([
            [prefix, b"1"].concat(),
            [prefix, b"\xfe\n"].concat(),
            prefix.to_vec(),
        ]) {
            commands.push(vec![b"SET".to_vec(), name, b"v".to_vec()]);
        }
    }
    for reply in server.send_all(None, &commands).unwrap() {
        reply.unwrap();
    }
    least_user(&server, "~*");
    for (prefix, _) in cases {
        let scope = scope(&[prefix]);
        let mut reader = open(&server, 0, scope.clone()).await.unwrap();
        let expected = [
            prefix.to_vec(),
            [prefix, b"1"].concat(),
            [prefix, b"\xfe\n"].concat(),
        ];
        let read = names(&mut reader, prefix).await;
        assert_eq!(read, expected, "{}", prefix.escape_ascii());
        // The same bytes name the key again.
        for name in read {
            let key = admitted(&scope, &name);
            assert_eq!(reader.ttl(&key).await, Ok(Ttl::Persistent));
            assert!(matches!(
                reader.inspect(&key, None).await,
                Ok(Inspected::Found { .. })
            ));
        }
    }
}

#[tokio::test]
async fn an_expiry_tells_missing_from_persistent() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    seed(
        &server,
        &[
            &[b"SET", b"app:kept", b""],
            &[b"SET", b"app:soon", b"x", b"PX", b"60000"],
            &[b"SET", b"app:gone", b"x", b"PX", b"30"],
            &[b"SET", b"app:deleted", b"x"],
            &[b"DEL", b"app:deleted"],
        ],
    );
    least_user(&server, "~app:*");
    tokio::time::sleep(Duration::from_millis(60)).await;
    let scope = scope(&[b"app:"]);
    let mut reader = open(&server, 0, scope.clone()).await.unwrap();
    // An empty string is a key like any other.
    let kept = admitted(&scope, b"app:kept");
    assert_eq!(reader.ttl(&kept).await, Ok(Ttl::Persistent));
    let (_, length, ttl, preview) = found(reader.inspect(&kept, SOME).await.unwrap());
    assert_eq!((length, ttl), (Some(0), Ttl::Persistent));
    assert!(preview.unwrap().whole);
    let left = reader.ttl(&admitted(&scope, b"app:soon")).await.unwrap();
    assert!(matches!(left, Ttl::Left(1..=60_000)), "{left:?}");
    for missing in [b"app:gone".as_slice(), b"app:deleted", b"app:never"] {
        let key = admitted(&scope, missing);
        assert_eq!(reader.ttl(&key).await, Ok(Ttl::Missing));
        assert_eq!(reader.inspect(&key, SOME).await, Ok(Inspected::Missing));
    }
}

#[tokio::test]
async fn each_type_previews_within_its_bounds() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    let mut commands: Vec<Vec<Vec<u8>>> = Vec::new();
    for n in 0..400 {
        let n = n.to_string();
        let n = n.as_bytes();
        commands.push(args(&[b"HSET", b"app:hash", n, b"value"]));
        commands.push(args(&[b"RPUSH", b"app:list", n]));
        commands.push(args(&[b"SADD", b"app:set", b"m", n]));
        commands.push(args(&[b"ZADD", b"app:zset", n, n]));
        commands.push(args(&[
            b"XADD",
            b"app:stream",
            b"*",
            b"n",
            n,
            b"kind",
            b"x",
        ]));
    }
    commands.push(args(&[b"HSET", b"app:small", b"a", b"1", b"b\xff", b"2"]));
    commands.push(args(&[
        b"ZADD",
        b"app:scores",
        b"-inf",
        b"low",
        b"1.5",
        b"mid",
    ]));
    commands.push(args(&[b"SET", b"app:text", &[b'x'; 5000]]));
    for reply in server.send_all(None, &commands).unwrap() {
        reply.unwrap();
    }
    least_user(&server, "~app:*");
    let scope = scope(&[b"app:"]);
    let mut reader = open(&server, 0, scope.clone()).await.unwrap();
    let mut read = async |name: &str, bounds| {
        let key = admitted(&scope, name.as_bytes());
        let (kind, length, _, preview) = found(reader.inspect(&key, bounds).await.unwrap());
        (kind, length.unwrap(), preview)
    };
    for (name, kind, length) in [
        ("app:hash", KeyType::Hash, 400),
        ("app:list", KeyType::List, 400),
        ("app:set", KeyType::Set, 401),
        ("app:zset", KeyType::ZSet, 400),
        ("app:stream", KeyType::Stream, 400),
    ] {
        // For names alone, nothing of the value.
        assert_eq!(
            read(name, None).await,
            (kind.clone(), length, Err(Omitted::NotAllowed))
        );
        let (_, _, preview) = read(name, SOME).await;
        let preview = preview.unwrap();
        assert!(!preview.whole, "{name}");
        match &preview.content {
            Content::Items(items) => {
                assert_eq!(items.len(), 10, "{name}");
                if kind == KeyType::List {
                    assert_eq!(items[9].bytes, b"9");
                }
            }
            Content::Pairs(pairs) => assert_eq!(pairs.len(), 10),
            Content::Scored(scored) => {
                assert_eq!((scored.len(), scored[9].1), (10, 9.0));
                assert_eq!(scored[9].0.bytes, b"9");
            }
            // Two fields each: ten fields are five entries.
            Content::Entries(entries) => {
                assert_eq!(entries.len(), 5);
                assert_eq!(entries[4].1[0].1.bytes, b"4");
            }
            Content::Text(_) => panic!("{name} is no string"),
        }
    }
    let (_, _, small) = read("app:small", SOME).await;
    let small = small.unwrap();
    assert!(small.whole);
    let Content::Pairs(mut pairs) = small.content else {
        panic!("a hash has pairs");
    };
    pairs.sort_by(|a, b| a.0.bytes.cmp(&b.0.bytes));
    assert_eq!(pairs[1].0.bytes, b"b\xff");
    let (_, _, scores) = read("app:scores", SOME).await;
    let Content::Scored(scores) = scores.unwrap().content else {
        panic!("a sorted set has scores");
    };
    assert_eq!((scores[0].1, scores[1].1), (f64::NEG_INFINITY, 1.5));
    // Exactly the bytes asked for; and none asked is one, not all.
    for (asked, given) in [(1000, 1000), (0, 1)] {
        let bounds = Some(Bounds {
            elements: 0,
            bytes: asked,
        });
        let (_, length, text) = read("app:text", bounds).await;
        let text = text.unwrap();
        let Content::Text(cut) = text.content else {
            panic!("a string has text");
        };
        assert_eq!((cut.bytes.len(), cut.length, length), (given, 5000, 5000));
        assert!(!text.whole);
        let (_, _, list) = read("app:list", bounds).await;
        assert!(matches!(list.unwrap().content, Content::Items(items) if items.len() == 1));
    }
}

#[tokio::test]
async fn a_range_that_just_fits_is_whole_and_one_element_more_is_not() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    let mut commands: Vec<Vec<Vec<u8>>> = Vec::new();
    // `SOME` is ten elements.
    for (name, count) in [("fits", 10), ("over", 11)] {
        for n in 0..count {
            let n = n.to_string();
            let n = n.as_bytes();
            let key = |kind: &str| format!("app:{kind}:{name}").into_bytes();
            commands.push(args(&[b"RPUSH", &key("list"), n]));
            commands.push(args(&[b"ZADD", &key("zset"), n, n]));
            commands.push(args(&[b"XADD", &key("stream"), b"*", b"n", n]));
        }
    }
    // What is past the preview does not cost it, however large.
    let huge = vec![b'x'; 5_000_000];
    commands.push(args(&[b"RPUSH", b"app:list:over", &huge]));
    commands.push(args(&[b"ZADD", b"app:zset:over", b"99", &huge]));
    commands.push(args(&[b"XADD", b"app:stream:over", b"*", b"n", &huge]));
    for reply in server.send_all(None, &commands).unwrap() {
        reply.unwrap();
    }
    least_user(&server, "~app:*");
    let scope = scope(&[b"app:"]);
    let mut reader = open(&server, 0, scope.clone()).await.unwrap();
    for kind in ["list", "zset", "stream"] {
        for (name, length, whole) in [("fits", 10, true), ("over", 12, false)] {
            let name = format!("app:{kind}:{name}");
            let key = admitted(&scope, name.as_bytes());
            let (_, told, _, preview) = found(reader.inspect(&key, SOME).await.unwrap());
            let preview = preview.unwrap();
            let shown = match &preview.content {
                Content::Items(items) => items.len(),
                Content::Scored(scored) => scored.len(),
                Content::Entries(entries) => entries.len(),
                Content::Text(_) | Content::Pairs(_) => panic!("{name}"),
            };
            assert_eq!(
                (told, shown, preview.whole),
                (Some(length), 10, whole),
                "{name}"
            );
        }
    }
}

#[tokio::test]
async fn one_huge_element_leaves_what_is_known_of_its_key() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    let huge = vec![b'x'; 5_000_000];
    seed(
        &server,
        &[
            &[b"HSET", b"app:hash", b"field", &huge],
            &[b"RPUSH", b"app:list", &huge],
            &[b"SADD", b"app:set", &huge],
            &[b"ZADD", b"app:zset", b"1", &huge],
            &[b"XADD", b"app:stream", b"*", b"field", &huge],
            &[b"SETRANGE", b"app:string", b"49999999", b"x"],
            &[b"EXPIRE", b"app:hash", b"600"],
        ],
    );
    least_user(&server, "~app:*");
    let scope = scope(&[b"app:"]);
    let mut reader = open(&server, 0, scope.clone()).await.unwrap();
    for name in ["app:hash", "app:list", "app:set", "app:zset", "app:stream"] {
        let key = admitted(&scope, name.as_bytes());
        let (_, length, ttl, preview) = found(reader.inspect(&key, SOME).await.unwrap());
        assert_eq!(
            (length, preview),
            (Some(1), Err(Omitted::TooLarge)),
            "{name}"
        );
        assert_eq!(ttl == Ttl::Persistent, name != "app:hash");
        assert!(reader.usable(), "on a new connection");
    }
    let key = admitted(&scope, b"app:string");
    let (_, length, _, preview) = found(reader.inspect(&key, SOME).await.unwrap());
    assert_eq!(length, Some(50_000_000));
    let Content::Text(cut) = preview.unwrap().content else {
        panic!("a string has text");
    };
    assert_eq!((cut.bytes.len(), cut.length), (1000, 50_000_000));
}

#[tokio::test]
async fn a_step_of_names_too_large_is_asked_for_in_smaller_ones() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    let mut commands = Vec::new();
    for n in 0..1500 {
        let name = format!("app:{n:04}{}", "k".repeat(2000));
        commands.push(args(&[b"SET", name.as_bytes(), b"x"]));
    }
    server.send_all(None, &commands).unwrap();
    least_user(&server, "~app:*");
    let mut reader = open(&server, 0, scope(&[b"app:"])).await.unwrap();
    let step = reader.scan(b"app:", None, 0, 1000).await.unwrap();
    assert!(step.next != 0 && !step.keys.is_empty() && step.keys.len() < 1000);
    assert_eq!((step.long, step.passed), (0, 0));
    assert!(reader.usable());
    assert_eq!(names(&mut reader, b"app:").await.len(), 1500);
}

/// A name of so many bytes.
fn long(start: &str, bytes: usize, end: &str) -> Vec<u8> {
    let mut name = start.as_bytes().to_vec();
    name.resize(bytes - end.len(), b'k');
    name.extend(end.as_bytes());
    name
}

/// Every name under `app:`, `count` at a time, and how many were too long
/// of those `pattern` asks for.
async fn listed(reader: &mut Reader, pattern: Option<&str>, count: u32) -> (Vec<Vec<u8>>, u64) {
    let pattern = pattern.map(|text| Pattern::parse(text.as_bytes()).unwrap());
    let (mut found, mut too_long, mut cursor) = (Vec::new(), 0, 0);
    loop {
        let step = reader
            .scan(b"app:", pattern.as_ref(), cursor, count)
            .await
            .unwrap();
        found.extend(step.keys.iter().map(|key| key.bytes().to_vec()));
        too_long += step.long;
        cursor = step.next;
        if cursor == 0 {
            found.sort();
            return (found, too_long);
        }
    }
}

#[tokio::test]
async fn a_name_longer_than_a_reply_hides_no_other() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    const MIB: usize = 1024 * 1024;
    let mut expected: Vec<Vec<u8>> = (0..300)
        .map(|at| format!("app:{at:04}").into_bytes())
        .collect();
    // The longest that is given.
    expected.push(long("app:most", MAX_KEY_BYTES, ""));
    let mut names = expected.clone();
    names.extend([
        long("app:over", MAX_KEY_BYTES + 1, ""),
        long("app:big", 2 * MIB, ":a"),
        long("app:big", MIB + 1, ":b"),
        // Not authorized: in no name and no number.
        long("secret:PRIVATE", 2 * MIB, ":a"),
        long("App:", 2 * MIB, ":a"),
    ]);
    let commands: Vec<_> = names
        .iter()
        .map(|name| args(&[b"SET", name, b"x"]))
        .collect();
    for reply in server.send_all(None, &commands).unwrap() {
        reply.unwrap();
    }
    least_user(&server, "~app:*");
    let mut reader = open(&server, 0, scope(&[b"app:"])).await.unwrap();
    for count in [1, 100] {
        for (pattern, too_long) in [
            (None, 3),
            (Some("app:big*"), 2),
            (Some("app:*:a"), 1),
            (Some("app:*:c"), 0),
        ] {
            let (found, counted) = listed(&mut reader, pattern, count).await;
            assert!(found == expected, "{pattern:?} {count}");
            assert_eq!(counted, too_long, "{pattern:?} {count}");
        }
        assert!(reader.usable());
    }
}

#[tokio::test]
async fn a_scan_has_a_hard_limit_and_passes_over_nothing_at_it() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    // Together more than one reply may have, each alone not.
    let mut commands = Vec::new();
    for at in 0..5 {
        commands.push(args(&[
            b"SET",
            &long(&format!("app:{at}"), MAX_SCAN_BYTES / 4, ""),
            b"x",
        ]));
        commands.push(args(&[b"SET", format!("app:{at}").as_bytes(), b"x"]));
    }
    for reply in server.send_all(None, &commands).unwrap() {
        reply.unwrap();
    }
    least_user(&server, "~app:*");
    let mut reader = open(&server, 0, scope(&[b"app:"])).await.unwrap();
    let (found, too_long) = listed(&mut reader, None, 1000).await;
    assert_eq!((found.len(), too_long), (5, 5));
    assert!(reader.usable());
    // One that is alone: an error, and never a cursor past it.
    let name = long("app:", MAX_SCAN_BYTES, "");
    server
        .send_all(None, &[args(&[b"FLUSHALL"]), args(&[b"SET", &name, b"x"])])
        .unwrap();
    assert_eq!(
        reader.scan(b"app:", None, 0, 100).await,
        Err(ReadError::ReplyTooLarge)
    );
    assert!(!reader.usable());
}

#[tokio::test]
async fn what_the_server_refuses_is_said_in_fixed_words() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    seed(&server, &[&[b"SET", b"app:PRIVATE-7f3a", b"x"]]);
    least_user(&server, "~other:*");
    let scope = scope(&[b"app:"]);
    let mut reader = open(&server, 0, scope.clone()).await.unwrap();
    let key = admitted(&scope, b"app:PRIVATE-7f3a");
    // The user's rights hold where the grant does not.
    let error = reader.ttl(&key).await.unwrap_err();
    assert_eq!(error, ReadError::Denied);
    assert!(!format!("{error} {error:?} {reader:?} {key:?}").contains("PRIVATE"));
    assert!(reader.usable(), "a refusal is an answer");
    server.send(&["ACL", "SETUSER", "reader", "-scan"]).unwrap();
    assert_eq!(
        reader.scan(b"app:", None, 0, 10).await,
        Err(ReadError::Denied)
    );
    // Signing in.
    let connect = async |spec: &ConnectSpec, password: &str| {
        let keys = HostKeys::default();
        Reader::connect(spec, &secrets(password), &keys, scope.clone(), soon())
            .await
            .err()
    };
    let good = spec(&server, 0);
    assert_eq!(connect(&good, PASSWORD).await, None);
    assert_eq!(connect(&good, "wrong").await, Some(ReadError::SignIn));
    assert_eq!(
        connect(&spec(&server, 99), PASSWORD).await,
        Some(ReadError::Server)
    );
    // Without its password a user is refused, never another's in its place.
    assert_eq!(connect(&good, "").await, Some(ReadError::SignIn));
    let mut nowhere = good.clone();
    nowhere.port = 1;
    assert_eq!(
        connect(&nowhere, PASSWORD).await,
        Some(ReadError::Unreachable)
    );
    let mut sql = good;
    sql.driver = tabletist_db::Driver::Postgres;
    assert_eq!(connect(&sql, PASSWORD).await, Some(ReadError::NotSupported));
}

#[tokio::test]
async fn a_cluster_is_not_read() {
    let Some(server) = TestServer::start(&["--cluster-enabled", "yes"]) else {
        return;
    };
    least_user(&server, "~*");
    assert_eq!(
        open(&server, 0, scope(&[b"app:"])).await.err(),
        Some(ReadError::NotSupported)
    );
}

/// How many clients the server has signed in as `reader`.
fn readers(server: &TestServer) -> usize {
    let clients = server.send(&["CLIENT", "LIST"]).unwrap();
    clients.matches("user=reader").count()
}

#[tokio::test]
async fn a_cancelled_read_closes_its_connection_and_the_next_one_works() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    seed(&server, &[&[b"SET", b"app:1", b"x"]]);
    least_user(&server, "~app:*");
    let scope = scope(&[b"app:"]);
    let key = admitted(&scope, b"app:1");
    let mut reader = open(&server, 0, scope.clone()).await.unwrap();
    assert_eq!(readers(&server), 1);
    // The server answers nobody for a while.
    server.send(&["CLIENT", "PAUSE", "1000", "ALL"]).unwrap();
    let waited = tokio::time::timeout(Duration::from_millis(200), reader.ttl(&key)).await;
    assert!(waited.is_err(), "the server is paused");
    assert!(!reader.usable());
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(readers(&server), 0, "with the reader still held");
    assert_eq!(reader.ttl(&key).await, Err(ReadError::Lost));
    let mut again = open(&server, 0, scope).await.unwrap();
    assert_eq!(again.ttl(&key).await, Ok(Ttl::Persistent));
    drop(again);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(readers(&server), 0);
}

#[tokio::test]
async fn only_a_programs_reads_reach_the_server() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    server.seed_bookshop(None);
    seed(&server, &[&[b"SET", b"app:text", b"x"]]);
    least_user(&server, "~*");
    let mut monitor = std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    monitor
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    monitor.write_all(&encode(&[b"MONITOR"])).unwrap();
    let mut lines = BufReader::new(monitor).lines();
    assert_eq!(lines.next().unwrap().unwrap(), "+OK");

    let scope = scope(&[
        b"app:",
        b"book:",
        b"config",
        b"events",
        b"queue:",
        b"session:",
        b"tags:",
        b"top:",
    ]);
    let mut reader = open(&server, 0, scope.clone()).await.unwrap();
    for prefix in scope.prefixes().iter() {
        for name in names(&mut reader, prefix.bytes()).await {
            let key = admitted(&scope, &name);
            reader.ttl(&key).await.unwrap();
            reader.inspect(&key, SOME).await.unwrap();
        }
    }
    let port_of_reader = |line: &str| line.contains("[0 127.0.0.1:");
    // The end of what is looked at.
    server.send(&["ECHO", "done"]).unwrap();
    let mut sent = std::collections::BTreeSet::new();
    for line in lines {
        let line = line.unwrap();
        assert!(port_of_reader(&line), "{line}");
        let command = line.split('"').nth(1).unwrap_or_default().to_uppercase();
        if command == "ECHO" {
            break;
        }
        assert!(PROGRAM_READS.contains(&command.as_str()), "{line}");
        sent.insert(command);
    }
    // All but SELECT, which database 0 needs none of.
    assert_eq!(sent.len(), PROGRAM_READS.len() - 1, "{sent:?}");
}

/// The approval names the user as the connection has it, so that is who
/// signs in: a name with spaces around it is not trimmed into another
/// user, nor a blank one into the default.
#[tokio::test]
async fn a_user_is_never_trimmed_into_another() {
    let Some(server) = TestServer::start(&[]) else {
        return;
    };
    least_user(&server, "~*");
    let with = async |user: &str, password: &str| {
        let mut spec = spec(&server, 0);
        spec.user = user.into();
        Reader::connect(
            &spec,
            &secrets(password),
            &HostKeys::default(),
            scope(&[b"app:"]),
            soon(),
        )
        .await
        .err()
    };
    assert_eq!(with("reader", PASSWORD).await, None);
    // The default user takes any password here: a blank name that became
    // it would sign in.
    assert_eq!(with("", "").await, None);
    for user in [" reader", "reader ", "\treader\n", " ", "\n", " default "] {
        assert_eq!(
            with(user, PASSWORD).await,
            Some(ReadError::SignIn),
            "{user:?}"
        );
    }
}
