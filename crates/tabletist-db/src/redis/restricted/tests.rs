//! Against servers of a script's making: what a real one does not do.
//! `tests/redis_restricted.rs` has the real one.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

use super::super::capped::REPLY_LIMIT;
use super::super::scope::Prefixes;
use super::*;

fn scope() -> Scope {
    Scope::new(serde_json::from_str::<Prefixes>(r#"["app:"]"#).unwrap())
}

fn key() -> ScopedKey {
    scope().admit(b"app:1".to_vec()).unwrap()
}

/// A reader signed in to a server that is the other end of a pipe.
async fn reader() -> (Reader, DuplexStream) {
    let (server, client) = tokio::io::duplex(64 * 1024);
    let reader = Reader {
        link: Some(Link::over(client).await.unwrap()),
        opening: None,
        scope: scope(),
        deadline: Instant::now() + Duration::from_secs(20),
    };
    (reader, server)
}

/// Answers each command with the next of `replies`, then hangs up; gives
/// back everything it was sent.
fn answer(mut server: DuplexStream, replies: Vec<Vec<u8>>) -> tokio::task::JoinHandle<Vec<u8>> {
    tokio::spawn(async move {
        let mut sent = Vec::new();
        for reply in replies {
            let mut part = vec![0; 4096];
            match server.read(&mut part).await {
                Ok(0) | Err(_) => return sent,
                Ok(read) => sent.extend_from_slice(&part[..read]),
            }
            if server.write_all(&reply).await.is_err() {
                return sent;
            }
        }
        sent
    })
}

fn replies(each: &[&str]) -> Vec<Vec<u8>> {
    each.iter().map(|reply| reply.as_bytes().to_vec()).collect()
}

#[test]
fn a_programs_commands_are_some_of_the_windows() {
    for name in PROGRAM_READS {
        assert!(super::super::READS.contains(&name), "{name}");
    }
    // The window's own list is as it was.
    assert_eq!(super::super::READS.len(), 29);
}

#[tokio::test]
async fn no_other_command_is_written() {
    let (mut reader, mut server) = reader().await;
    for args in [
        &[b"GET".as_slice(), b"app:1"][..],
        &[b"get", b"app:1"],
        &[b"HGETALL", b"app:1"],
        &[b"KEYS", b"*"],
        &[b"SET", b"app:1", b"x"],
        &[b"DEL", b"app:1"],
        &[b"INFO"],
        &[b"DBSIZE"],
        &[b"PING"],
        &[b"CONFIG", b"GET", b"databases"],
        &[b"EVAL", b"return 1", b"0"],
        &[b"JSON.GET", b"app:1"],
        &[b"CLIENT", b"SETNAME", b"x"],
        &[b"MEMORY", b"USAGE", b"app:1"],
        &[b"AUTH", b"x"],
        &[],
    ] {
        assert_eq!(reader.send(args).await, Err(ReadError::Refused));
    }
    // Nor for a key or a prefix out of its scope.
    let other: Prefixes = serde_json::from_str(r#"["other:"]"#).unwrap();
    let foreign = Scope::new(other).admit(b"other:1".to_vec()).unwrap();
    assert_eq!(reader.ttl(&foreign).await, Err(ReadError::OutOfScope));
    assert_eq!(
        reader.inspect(&foreign, None).await,
        Err(ReadError::OutOfScope)
    );
    for literal in [b"".as_slice(), b"ap", b"other:"] {
        assert_eq!(
            reader.scan(literal, None, 0, 10).await,
            Err(ReadError::OutOfScope)
        );
    }
    assert!(reader.usable());
    drop(reader);
    let mut written = Vec::new();
    server.read_to_end(&mut written).await.unwrap();
    assert_eq!(written, b"");
}

#[tokio::test]
async fn a_header_that_promises_more_than_comes_reserves_nothing_for_it() {
    // A collection of a thousand million items, a string of 100 GB, and
    // either inside another. The server then waits: nothing is reserved
    // for them (which would end the process), and the deadline ends it.
    for header in [
        "*1000000000\r\n",
        "%1000000000\r\n",
        "$100000000000\r\n",
        "*2\r\n$1\r\n0\r\n*2000000000\r\n",
    ] {
        let (mut reader, mut server) = reader().await;
        reader.by(Instant::now() + Duration::from_millis(100));
        server.write_all(b"").await.unwrap();
        let answering = tokio::spawn(async move {
            let _ = server.read(&mut [0; 512]).await;
            let _ = server.write_all(header.as_bytes()).await;
            // Until the client hangs up.
            let _ = server.read(&mut [0; 512]).await;
        });
        assert_eq!(
            reader.scan(b"app:", None, 0, 10).await,
            Err(ReadError::Timeout),
            "{header:?}"
        );
        assert!(!reader.usable());
        answering.await.unwrap();
    }
}

#[tokio::test]
async fn a_reply_past_the_limit_is_cut_off_at_it() {
    let (mut reader, mut server) = reader().await;
    let sending = tokio::spawn(async move {
        let _ = server.read(&mut [0; 512]).await;
        let mut sent = 0;
        let _ = server.write_all(b"$50000000\r\n").await;
        while server.write_all(&[b'x'; 4096]).await.is_ok() {
            sent += 4096;
        }
        sent
    });
    assert_eq!(reader.pttl(b"app:1").await, Err(ReadError::ReplyTooLarge));
    assert!(!reader.usable());
    assert_eq!(reader.ttl(&key()).await, Err(ReadError::Lost));
    // The limit, and what the pipe holds.
    assert!(sending.await.unwrap() <= REPLY_LIMIT + 128 * 1024);
}

#[tokio::test]
async fn a_read_that_is_dropped_or_late_closes_its_connection() {
    for dropped in [true, false] {
        let (mut reader, mut server) = reader().await;
        let mut sent = vec![0; 512];
        if dropped {
            let key = key();
            let reading = reader.ttl(&key);
            tokio::select! {
                _ = reading => panic!("nothing was answered"),
                read = server.read(&mut sent) => assert!(read.unwrap() > 0),
            }
        } else {
            reader.by(Instant::now() + Duration::from_millis(50));
            assert_eq!(reader.ttl(&key()).await, Err(ReadError::Timeout));
            assert!(server.read(&mut sent).await.unwrap() > 0);
        }
        // The server sees the end of it at once, with the reader still
        // held, and a late answer reaches nobody.
        let end = tokio::time::timeout(Duration::from_secs(5), server.read(&mut sent)).await;
        assert_eq!(end.unwrap().unwrap(), 0);
        assert!(!reader.usable());
        assert_eq!(reader.ttl(&key()).await, Err(ReadError::Lost));
    }
}

#[tokio::test]
async fn an_expiry_is_one_of_three_and_nothing_else_is_read_as_one() {
    let (mut reader, server) = reader().await;
    let sent = answer(
        server,
        replies(&[
            ":-2\r\n",
            ":-1\r\n",
            ":0\r\n",
            ":1500\r\n",
            ":-3\r\n",
            "$1\r\n5\r\n",
            "_\r\n",
        ]),
    );
    let key = key();
    let mut said = Vec::new();
    for _ in 0..7 {
        said.push(reader.ttl(&key).await);
    }
    assert_eq!(
        said,
        [
            Ok(Ttl::Missing),
            Ok(Ttl::Persistent),
            Ok(Ttl::Left(0)),
            Ok(Ttl::Left(1500)),
            Err(ReadError::Server),
            Err(ReadError::Server),
            Err(ReadError::Server),
        ]
    );
    let sent = String::from_utf8(sent.await.unwrap()).unwrap();
    assert_eq!(
        sent,
        "*2\r\n$4\r\nPTTL\r\n$5\r\napp:1\r\n".repeat(7),
        "nothing but PTTL"
    );
}

#[tokio::test]
async fn a_scan_gives_only_names_it_was_asked_for_and_never_guesses_its_end() {
    let (mut reader, server) = reader().await;
    let _sent = answer(
        server,
        replies(&[
            // A server that ignores MATCH.
            "*2\r\n$2\r\n17\r\n*3\r\n$8\r\nsecret:7\r\n$5\r\napp:1\r\n$4\r\napp:\r\n",
            "*2\r\n$1\r\nx\r\n*0\r\n",
            "*2\r\n$1\r\n0\r\n*1\r\n_\r\n",
            "*0\r\n",
        ]),
    );
    let Step { next, keys, .. } = reader.scan(b"app:", None, 0, 10).await.unwrap();
    let names: Vec<&[u8]> = keys.iter().map(ScopedKey::bytes).collect();
    assert_eq!((next, names), (17, vec![b"app:1".as_slice(), b"app:"]));
    for _ in 0..3 {
        assert_eq!(
            reader.scan(b"app:", None, 17, 10).await,
            Err(ReadError::Server)
        );
    }
}

#[tokio::test]
async fn a_name_past_what_was_asked_for_is_left_out_though_it_is_authorized() {
    let (mut reader, server) = reader().await;
    let _sent = answer(
        server,
        replies(&["*2\r\n$1\r\n0\r\n*2\r\n$5\r\napp:2\r\n$6\r\napp:12\r\n"]),
    );
    let Step { keys, .. } = reader.scan(b"app:1", None, 0, 10).await.unwrap();
    let names: Vec<&[u8]> = keys.iter().map(ScopedKey::bytes).collect();
    assert_eq!(names, [b"app:12"]);
}

/// A step's reply that begins with these headers, then a name of
/// `REPLY_LIMIT` twice over.
fn long_name(before: &str, start: &str) -> Vec<u8> {
    let length = 2 * REPLY_LIMIT;
    let mut reply = format!("{before}${length}\r\n{start}").into_bytes();
    reply.resize(reply.len() + length - start.len(), b'k');
    reply
}

#[tokio::test]
async fn names_too_long_are_read_past_and_only_authorized_ones_are_counted() {
    let pattern = Pattern::parse(b"app:*").unwrap();
    // A server that ignores MATCH: one of them is under no prefix.
    let mut said = long_name("*2\r\n$2\r\n17\r\n*4\r\n$5\r\napp:1\r\n", "secret:");
    said.extend(long_name("\r\n", "app:"));
    said.extend(b"\r\n$5\r\napp:2\r\n");
    let (mut reader, server) = reader().await;
    let _sent = answer(server, vec![said, b":-1\r\n".to_vec()]);
    let step = reader.scan(b"app:", Some(&pattern), 0, 10).await.unwrap();
    let names: Vec<&[u8]> = step.keys.iter().map(ScopedKey::bytes).collect();
    assert_eq!(names, [b"app:1", b"app:2"]);
    assert_eq!((step.next, step.long), (17, 1));
    assert_eq!(step.passed, 4 * REPLY_LIMIT);
    // The next reply is read as itself.
    assert_eq!(reader.ttl(&key()).await, Ok(Ttl::Persistent));
}

#[tokio::test]
async fn a_reply_with_a_long_name_that_is_not_right_gives_nothing() {
    let begins = "*2\r\n$1\r\n0\r\n*2\r\n";
    for (end, error) in [
        // It does not end where it said.
        ("kk$5\r\napp:1\r\n", ReadError::Lost),
        // A null of the server's own is no name that was read past.
        ("\r\n_\r\n", ReadError::Server),
        ("\r\n$-1\r\n", ReadError::Server),
        ("\r\n:1\r\n", ReadError::Server),
        // Another that cannot be read to its end.
        ("\r\n$536870912\r\n", ReadError::Lost),
    ] {
        let mut said = long_name(begins, "app:");
        said.extend(end.as_bytes());
        let (mut reader, server) = reader().await;
        let _sent = answer(server, vec![said]);
        // Too large is asked again, on a connection a test has none of.
        assert_eq!(
            reader.scan(b"app:", None, 0, 10).await,
            Err(error),
            "{end:?}"
        );
    }
    let (mut reader, server) = reader().await;
    let _sent = answer(server, replies(&["*2\r\n$1\r\n0\r\n*1\r\n$536870912\r\n"]));
    assert_eq!(
        reader.scan(b"app:", None, 0, 1).await,
        Err(ReadError::ReplyTooLarge)
    );
    assert!(!reader.usable());
}

#[tokio::test]
async fn a_scan_that_ends_within_a_long_name_closes_its_connection() {
    for dropped in [true, false] {
        let (mut reader, mut server) = reader().await;
        let mut part = vec![0; 512];
        let begun = long_name("*2\r\n$1\r\n0\r\n*1\r\n", "app:");
        let begun = &begun[..REPLY_LIMIT];
        if dropped {
            tokio::select! {
                _ = reader.scan(b"app:", None, 0, 10) => panic!("it did not end"),
                () = async {
                    assert!(server.read(&mut part).await.unwrap() > 0);
                    server.write_all(begun).await.unwrap();
                } => {}
            }
        } else {
            reader.by(Instant::now() + Duration::from_millis(200));
            let (read, ()) = tokio::join!(reader.scan(b"app:", None, 0, 10), async {
                assert!(server.read(&mut part).await.unwrap() > 0);
                let _ = server.write_all(begun).await;
            });
            assert_eq!(read, Err(ReadError::Timeout));
        }
        let end = tokio::time::timeout(Duration::from_secs(5), server.read(&mut part)).await;
        assert_eq!(end.unwrap().unwrap(), 0);
        assert!(!reader.usable());
    }
}

#[tokio::test]
async fn a_reader_that_is_dropped_closes_its_socket_whoever_else_holds_the_connection() {
    let (reader, mut server) = reader().await;
    let held = reader.link.as_ref().unwrap().conn.clone();
    drop(reader);
    let end = tokio::time::timeout(Duration::from_secs(5), server.read(&mut [0; 8])).await;
    assert_eq!(end.unwrap().unwrap(), 0);
    drop(held);
}

#[tokio::test]
async fn a_key_that_changes_while_it_is_read_is_said_to() {
    let bounds = Some(Bounds {
        elements: 5,
        bytes: 100,
    });
    let wrong = "-WRONGTYPE Operation against a key PRIVATE\r\n";
    for (script, said) in [
        (vec!["+hash\r\n", wrong], Err(ReadError::KeyChanged)),
        (
            vec!["+hash\r\n", ":3\r\n", wrong],
            Err(ReadError::KeyChanged),
        ),
        // Gone by the end: what was read of it is not given.
        (
            vec!["+string\r\n", ":6\r\n", "$6\r\nsecret\r\n", ":-2\r\n"],
            Ok(Inspected::Missing),
        ),
        (vec!["+none\r\n"], Ok(Inspected::Missing)),
        (vec!["-NOPERM PRIVATE\r\n"], Err(ReadError::Denied)),
        (vec!["-LOADING PRIVATE\r\n"], Err(ReadError::Server)),
        (vec!["+hash\r\n", ":-4\r\n"], Err(ReadError::Server)),
    ] {
        let (mut reader, server) = reader().await;
        let _sent = answer(server, replies(&script));
        let answered = reader.inspect(&key(), bounds).await;
        assert!(!format!("{answered:?}").contains("PRIVATE"));
        assert_eq!(answered, said, "{script:?}");
    }
    let (mut reader, server) = reader().await;
    drop(server);
    assert_eq!(reader.inspect(&key(), bounds).await, Err(ReadError::Lost));
}

/// The length is read before the value: one that grew in between is never
/// said to be all there, nor one the server did not finish.
#[tokio::test]
async fn a_value_that_grew_since_it_was_measured_is_not_whole() {
    let bounds = Some(Bounds {
        elements: 2,
        bytes: 4,
    });
    // The script, the length that is told, and whether the preview is whole.
    for (script, length, whole) in [
        // As long as is given, and no longer.
        (vec!["+string\r\n", ":4\r\n", "$4\r\nabcd\r\n"], 4, true),
        // Longer than was measured, but all of it is given.
        (vec!["+string\r\n", ":2\r\n", "$4\r\nabcd\r\n"], 4, true),
        // It grew past what is given: measured again.
        (
            vec!["+string\r\n", ":4\r\n", "$5\r\nabcde\r\n", ":9\r\n"],
            9,
            false,
        ),
        // And shrank before it was: still not whole.
        (
            vec!["+string\r\n", ":4\r\n", "$5\r\nabcde\r\n", ":1\r\n"],
            5,
            false,
        ),
        // Known to be longer: not measured twice.
        (vec!["+string\r\n", ":9\r\n", "$5\r\nabcde\r\n"], 9, false),
        // Fewer than were asked for are all there are.
        (vec!["+list\r\n", ":1\r\n", "*1\r\n$1\r\na\r\n"], 1, true),
        // The server has more of the set to go through.
        (
            vec!["+set\r\n", ":1\r\n", "*2\r\n$1\r\n7\r\n*1\r\n$1\r\na\r\n"],
            1,
            false,
        ),
        (
            vec!["+set\r\n", ":1\r\n", "*2\r\n$1\r\n0\r\n*1\r\n$1\r\na\r\n"],
            1,
            true,
        ),
    ] {
        let (mut reader, server) = reader().await;
        let mut said = script.clone();
        said.push(":-1\r\n");
        let _sent = answer(server, replies(&said));
        let Ok(Inspected::Found {
            length: told,
            preview: Ok(preview),
            ..
        }) = reader.inspect(&key(), bounds).await
        else {
            panic!("{script:?}");
        };
        assert_eq!((told, preview.whole), (Some(length), whole), "{script:?}");
        if let Content::Text(text) = preview.content {
            assert!(text.bytes.len() <= 4, "{script:?}");
            assert_eq!(text.length, length, "{script:?}");
        }
    }
}

/// A list, a sorted set and a stream are asked for one element more than is
/// given, and only that reply says whether there is more. The length is not
/// read again: a value that grew and shrank would have the same one.
#[tokio::test]
async fn one_element_more_says_whether_a_range_is_whole() {
    let bounds = Some(Bounds {
        elements: 2,
        bytes: 100,
    });
    let list = |name: &str| format!("$1\r\n{name}\r\n");
    let scored = |name: &str| format!("*2\r\n$1\r\n{name}\r\n,1\r\n");
    let entry = |name: &str| format!("*2\r\n$3\r\n1-1\r\n*2\r\n$1\r\nf\r\n$1\r\n{name}\r\n");
    type Element<'a> = &'a dyn Fn(&str) -> String;
    let kinds: [(&str, Element, [&str; 2]); 3] = [
        ("list", &list, ["LRANGE 0 2", "LRANGE 0 1"]),
        (
            "zset",
            &scored,
            ["ZRANGE 0 2 WITHSCORES", "ZRANGE 0 1 WITHSCORES"],
        ),
        (
            "stream",
            &entry,
            ["XRANGE - + COUNT 3", "XRANGE - + COUNT 2"],
        ),
    ];
    for (kind, element, [one_more, no_more]) in kinds {
        // The length that was measured, what the range gave, how it was
        // asked for, and whether the preview is whole.
        for (length, given, asked, whole) in [
            (2, &["a", "b"][..], one_more, true),
            (1, &["a"], one_more, true),
            // It grew for the time of the range alone.
            (2, &["a", "b", "Z"], one_more, false),
            // It grew within what is given, or shrank: not what was measured.
            (1, &["a", "b"], one_more, false),
            (2, &["a"], one_more, false),
            // Known to be longer: no more is read than is given.
            (3, &["a", "b"], no_more, false),
        ] {
            let case = format!("{kind} {length} {given:?}");
            let range: String = given.iter().map(|name| element(name)).collect();
            let (mut reader, server) = reader().await;
            let sent = answer(
                server,
                replies(&[
                    &format!("+{kind}\r\n"),
                    &format!(":{length}\r\n"),
                    &format!("*{}\r\n{range}", given.len()),
                    ":-1\r\n",
                ]),
            );
            let Ok(Inspected::Found {
                length: told,
                preview: Ok(preview),
                ..
            }) = reader.inspect(&key(), bounds).await
            else {
                panic!("{case}");
            };
            assert_eq!((told, preview.whole), (Some(length), whole), "{case}");
            let shown: Vec<Vec<u8>> = match preview.content {
                Content::Items(items) => items.into_iter().map(|item| item.bytes).collect(),
                Content::Scored(scored) => scored.into_iter().map(|(cut, _)| cut.bytes).collect(),
                Content::Entries(entries) => entries
                    .into_iter()
                    .map(|(_, mut fields)| fields.remove(0).1.bytes)
                    .collect(),
                Content::Text(_) | Content::Pairs(_) => panic!("{case}"),
            };
            let expected: Vec<&[u8]> = given.iter().take(2).map(|name| name.as_bytes()).collect();
            assert_eq!(shown, expected, "{case}");
            // The words that were sent, without their lengths and the key.
            let sent = String::from_utf8(sent.await.unwrap()).unwrap();
            let words: Vec<&str> = sent
                .split("\r\n")
                .filter(|word| !word.starts_with(['*', '$']) && *word != "app:1")
                .collect();
            let words = words.join(" ");
            assert!(words.contains(&format!("{asked} PTTL")), "{case}: {words}");
        }
    }
}

#[tokio::test]
async fn a_modules_type_has_no_length_and_no_preview() {
    for (name, kind) in [
        ("ReJSON-RL", KeyType::Json),
        ("MBbloom--", KeyType::Other("MBbloom--".into())),
    ] {
        let (mut reader, server) = reader().await;
        let sent = answer(server, replies(&[&format!("+{name}\r\n"), ":9\r\n"]));
        let bounds = Some(Bounds {
            elements: 5,
            bytes: 100,
        });
        assert_eq!(
            reader.inspect(&key(), bounds).await,
            Ok(Inspected::Found {
                kind,
                length: None,
                ttl: Ttl::Left(9),
                preview: Err(Omitted::Unsupported),
            })
        );
        let sent = String::from_utf8(sent.await.unwrap()).unwrap();
        assert_eq!(sent.matches("app:1").count(), 2, "TYPE and PTTL alone");
    }
}

#[test]
fn a_preview_stops_at_its_elements_and_its_bytes() {
    let values = |each: &[&str]| -> Vec<Value> {
        each.iter()
            .map(|text| Value::BulkString(text.as_bytes().to_vec()))
            .collect()
    };
    let mut room = Room::of(2, 100);
    assert_eq!(room.items(values(&["a", "b", "c"])).unwrap().len(), 2);
    assert!(!room.whole);
    let mut room = Room::of(10, 4);
    let cut = room.items(values(&["abc", "defgh", "i"])).unwrap();
    assert_eq!(cut.len(), 2);
    assert_eq!(
        (cut[1].bytes.as_slice(), cut[1].length),
        (b"d".as_slice(), 5)
    );
    assert!(!room.whole);
    let mut room = Room::of(2, 6);
    assert_eq!(
        room.pairs(values(&["a", "1", "b", "234"])).unwrap().len(),
        2
    );
    assert!(room.whole);
    assert_eq!(room.pairs(values(&["a"])), Err(ReadError::Server));
}
