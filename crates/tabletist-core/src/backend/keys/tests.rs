//! Over a `redis-server` each test starts. Without the binary each prints
//! "skipped" and passes.

use tabletist_access::wire::{InspectKeyAsked, KeyTtlAsked, KeysAsked, Request, Response};
use tabletist_access::{Gateway, Stop, Why, code};
use tabletist_db::fixtures::redis_server::TestServer;
use tabletist_db::redis::bytes::KeyBytes;
use tabletist_db::redis::restricted::PROGRAM_READS;
use tabletist_runtime::keys::KeysLimits as Limits;

use super::super::AppGateway;
use super::*;
use crate::connections::target::keys_target;
use crate::connections::{Agents, SavedConnection};
use crate::env::Environment;

const NAME: &str = "Bookshop cache · dev";

/// A server on which `reader` may do no more than programs need.
fn server() -> Option<TestServer> {
    let server = TestServer::start(&[])?;
    let rights: Vec<String> = PROGRAM_READS
        .iter()
        .map(|name| format!("+{}", name.to_lowercase()))
        .collect();
    let mut rule = vec!["ACL", "SETUSER", "reader", "reset", "on", "nopass", "~*"];
    rule.extend(rights.iter().map(String::as_str));
    server.send(&rule).unwrap();
    Some(server)
}

fn seed(server: &TestServer, commands: &[&[&str]]) {
    let commands: Vec<Vec<Vec<u8>>> = commands
        .iter()
        .map(|words| words.iter().map(|word| word.as_bytes().to_vec()).collect())
        .collect();
    for reply in server.send_all(None, &commands).unwrap() {
        reply.unwrap();
    }
}

fn allowed(access: KeysAccess, prefixes: &[&str]) -> KeysAllowed {
    let prefixes = serde_json::from_value(serde_json::json!(prefixes)).unwrap();
    KeysAllowed {
        access,
        prefixes,
        limits: Limits::default(),
    }
}

fn served(server: &TestServer, id: &str, database: u32, allowed: KeysAllowed) -> RedisServed {
    let mut spec = ConnectSpec::redis("127.0.0.1", server.port);
    spec.user = "reader".into();
    spec.redis.get_or_insert_default().database = database;
    let saved = SavedConnection {
        id: ConnectionId(id.into()),
        name: "Bookshop cache".into(),
        group: None,
        environment: Environment::Dev,
        read_only: None,
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        onepassword: None,
        spec,
        agents: Agents::default(),
    };
    RedisServed {
        target: keys_target(&saved).unwrap(),
        id: saved.id,
        name: match id {
            "cache" => NAME.to_owned(),
            other => other.to_owned(),
        },
        environment: Some("dev".into()),
        spec: saved.spec,
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        allowed,
    }
}

fn gateway(served: Vec<RedisServed>) -> AppGateway {
    let gateway = AppGateway::new(Keyring::memory());
    gateway.set_redis(served, &HostKeys::default());
    gateway.set_serving(true);
    gateway
}

async fn ask(gateway: &AppGateway, request: Request) -> Result<Response, Refused> {
    ask_until(gateway, request, &Stop::new()).await
}

async fn ask_until(
    gateway: &AppGateway,
    request: Request,
    stop: &Stop,
) -> Result<Response, Refused> {
    tabletist_access::requests::run(gateway, stop, &request, 5)
        .await
        .0
}

fn list(connection: &str, continuation: Option<String>, limit: Option<u32>) -> Request {
    Request::Keys(KeysAsked {
        connection: connection.into(),
        pattern: None,
        continuation,
        limit,
        timeout_ms: None,
    })
}

fn inspect(connection: &str, key: &str) -> Request {
    Request::InspectKey(InspectKeyAsked {
        connection: connection.into(),
        key: KeyBytes::Text(key.into()),
        timeout_ms: None,
    })
}

fn ttl(key: &str, timeout_ms: Option<u64>) -> Request {
    Request::KeyTtl(KeyTtlAsked {
        connection: NAME.into(),
        key: KeyBytes::Text(key.into()),
        timeout_ms,
    })
}

/// A page's names and its continuation.
async fn page(
    gateway: &AppGateway,
    continuation: Option<String>,
    limit: u32,
) -> Result<(Vec<String>, Option<String>), Refused> {
    match ask(gateway, list(NAME, continuation, Some(limit))).await? {
        Response::Keys { page } => Ok((
            page.keys.into_iter().map(|key| key.key).collect(),
            page.continuation,
        )),
        other => panic!("{other:?}"),
    }
}

/// How many sessions of `reader` the server has.
fn sessions(server: &TestServer) -> usize {
    let clients = server.send(&["CLIENT", "LIST"]).unwrap();
    clients.matches("user=reader").count()
}

/// Waits until the server has `count` sessions of `reader`.
async fn settled(server: &TestServer, count: usize) {
    for _ in 0..200 {
        if sessions(server) == count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(sessions(server), count);
}

fn code_of<T: std::fmt::Debug>(answer: Result<T, Refused>) -> &'static str {
    answer.unwrap_err().code
}

#[tokio::test]
async fn two_databases_are_two_connections_each_with_its_own_grant() {
    let Some(server) = server() else {
        return;
    };
    seed(
        &server,
        &[
            &["SET", "cart:9", "zero"],
            &["SET", "session:1", "zero"],
            &["SELECT", "2"],
            &["SET", "cart:9", "two"],
            &["SET", "session:1", "two"],
        ],
    );
    let gateway = gateway(vec![
        served(&server, "zero", 0, allowed(KeysAccess::Values, &["cart:"])),
        served(&server, "two", 2, allowed(KeysAccess::Names, &["cart:"])),
    ]);
    let Ok(Response::KeyInspected { key }) = ask(&gateway, inspect("zero", "cart:9")).await else {
        panic!("not inspected");
    };
    let told = serde_json::to_value(&key).unwrap();
    assert_eq!(told["preview"]["string"]["value"], "zero");
    let Ok(Response::KeyInspected { key }) = ask(&gateway, inspect("two", "cart:9")).await else {
        panic!("not inspected");
    };
    let told = serde_json::to_value(&key).unwrap();
    assert_eq!(told["preview"], serde_json::Value::Null);
    assert_eq!(
        (&told["length"], &told["type"]),
        (&3.into(), &"string".into())
    );
    for connection in ["zero", "two"] {
        assert_eq!(
            code_of(ask(&gateway, inspect(connection, "session:1")).await),
            code::KEY_NOT_ALLOWED
        );
    }
}

#[tokio::test]
async fn nothing_is_served_until_access_is_on_or_without_a_grant() {
    let Some(server) = server() else {
        return;
    };
    let cache = served(&server, "cache", 0, allowed(KeysAccess::Values, &["s"]));
    let gateway = AppGateway::new(Keyring::memory());
    gateway.set_redis(vec![cache.clone()], &HostKeys::default());
    assert!(gateway.redis().is_empty());
    assert_eq!(
        code_of(page(&gateway, None, 1).await),
        code::UNKNOWN_CONNECTION
    );
    gateway.set_serving(true);
    assert!(page(&gateway, None, 1).await.is_ok());
    // Never by the policy that serves SQL, whichever it is.
    gateway.set_redis(Vec::new(), &HostKeys::default());
    gateway.set_policy(super::super::agentable(&[]), HostKeys::default());
    assert_eq!(
        code_of(page(&gateway, None, 1).await),
        code::UNKNOWN_CONNECTION
    );
}

/// What a person may do while a call reads.
type Change = fn(&AppGateway, &RedisServed);

fn set(gateway: &AppGateway, served: Vec<RedisServed>) {
    gateway.set_redis(served, &HostKeys::default());
}

const CHANGES: [(&str, Change, bool); 7] = [
    ("turned off", |gateway, _| set(gateway, Vec::new()), false),
    (
        "narrowed",
        |gateway, cache| {
            let mut cache = cache.clone();
            cache.allowed = allowed(KeysAccess::Values, &["session:1"]);
            set(gateway, vec![cache]);
        },
        true,
    ),
    (
        "names alone",
        |gateway, cache| {
            let mut cache = cache.clone();
            cache.allowed.access = KeysAccess::Names;
            set(gateway, vec![cache]);
        },
        true,
    ),
    (
        "another database",
        |gateway, cache| {
            let mut cache = cache.clone();
            cache.spec.redis.get_or_insert_default().database = 3;
            set(gateway, vec![cache]);
        },
        true,
    ),
    ("access off", |gateway, _| gateway.set_serving(false), false),
    (
        "every session closed",
        |gateway, _| gateway.close_all(),
        true,
    ),
    (
        "off and on again",
        |gateway, cache| {
            set(gateway, Vec::new());
            set(gateway, vec![cache.clone()]);
        },
        true,
    ),
];

#[tokio::test]
async fn a_change_during_a_read_gives_no_answer_and_ends_its_session() {
    let Some(server) = server() else {
        return;
    };
    seed(&server, &[&["SET", "session:1", "PRIVATE-7f3a"]]);
    let cache = served(
        &server,
        "cache",
        0,
        allowed(KeysAccess::Values, &["session:"]),
    );
    for (name, change, still) in CHANGES {
        let gateway = gateway(vec![cache.clone()]);
        assert!(ask(&gateway, inspect(NAME, "session:1")).await.is_ok());
        assert_eq!(sessions(&server), 1, "{name}");
        server.send(&["CLIENT", "PAUSE", "600", "ALL"]).unwrap();
        let begun = Instant::now();
        let read = tokio::spawn({
            let gateway = gateway.clone();
            async move { ask(&gateway, inspect(NAME, "session:1")).await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!read.is_finished(), "{name}");
        change(&gateway, &cache);
        let refused = read.await.unwrap().unwrap_err();
        // Ended by the change, not by the answer that came after it.
        assert!(begun.elapsed() < Duration::from_millis(500), "{name}");
        let expected = match still {
            true => code::BUSY,
            false => code::UNKNOWN_CONNECTION,
        };
        assert_eq!(refused.code, expected, "{name}");
        assert!(!refused.message.contains("PRIVATE"));
        settled(&server, 0).await;
    }
}

#[tokio::test]
async fn a_change_ends_the_free_session_and_the_listings_and_the_same_policy_ends_none() {
    let Some(server) = server() else {
        return;
    };
    seed(
        &server,
        &[&["MSET", "session:1", "a", "session:2", "b", "session:3", "c"]],
    );
    let cache = served(
        &server,
        "cache",
        0,
        allowed(KeysAccess::Values, &["session:"]),
    );
    for (name, change, _) in CHANGES {
        let gateway = gateway(vec![cache.clone()]);
        let (first, token) = page(&gateway, None, 1).await.unwrap();
        // What the app sends again and again, as it is: nothing ends.
        set(&gateway, vec![cache.clone()]);
        gateway.set_policy(Vec::new(), HostKeys::default());
        let (second, next) = page(&gateway, token.clone(), 1).await.unwrap();
        assert_ne!(first, second);
        assert_eq!(
            code_of(page(&gateway, token, 1).await),
            code::UNKNOWN_CONTINUATION
        );
        assert_eq!(sessions(&server), 1);
        change(&gateway, &cache);
        settled(&server, 0).await;
        // Though the grant is as it was again.
        gateway.set_serving(true);
        set(&gateway, vec![cache.clone()]);
        assert_eq!(
            code_of(page(&gateway, next, 1).await),
            code::UNKNOWN_CONTINUATION,
            "{name}"
        );
    }
}

/// A connection reached through SSH is trusted by its host's key too.
/// A change that comes while a call has the turn, or is next for it, finds
/// the session held: the call closes it, though it is refused before it
/// reads anything.
#[tokio::test]
async fn a_call_refused_before_it_reads_leaves_no_session_of_a_grant_that_is_over() {
    let Some(server) = server() else {
        return;
    };
    seed(&server, &[&["SET", "session:1", "a"]]);
    let cache = served(
        &server,
        "cache",
        0,
        allowed(KeysAccess::Values, &["session:"]),
    );
    let gateway = gateway(vec![cache.clone()]);
    let turn = |gateway: &AppGateway| {
        let state = lock(&gateway.keys().state);
        Arc::clone(&state.turns[&cache.id])
    };
    // The one that is next in line.
    assert!(ask(&gateway, inspect(NAME, "session:1")).await.is_ok());
    let held = turn(&gateway).lock_owned().await;
    let next = tokio::spawn({
        let gateway = gateway.clone();
        async move { ask(&gateway, inspect(NAME, "session:1")).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    set(&gateway, Vec::new());
    assert_eq!(sessions(&server), 1, "held, so the change could not");
    drop(held);
    assert_eq!(code_of(next.await.unwrap()), code::UNKNOWN_CONNECTION);
    settled(&server, 0).await;
    // The way out of a call with an unknown continuation: it lets go of the
    // turn, and closes what a change that came before could not.
    set(&gateway, vec![cache.clone()]);
    assert!(ask(&gateway, inspect(NAME, "session:1")).await.is_ok());
    let held = turn(&gateway).lock_owned().await;
    set(&gateway, Vec::new());
    assert_eq!(sessions(&server), 1);
    gateway.keys().let_go(held);
    settled(&server, 0).await;
    // Under a grant that holds, it keeps the session for the next call, and
    // leaves nothing in the calls' place.
    set(&gateway, vec![cache.clone()]);
    assert!(ask(&gateway, inspect(NAME, "session:1")).await.is_ok());
    let unknown = page(&gateway, Some("scan_none".into()), 1).await;
    assert_eq!(code_of(unknown), code::UNKNOWN_CONTINUATION);
    assert!(lock(&gateway.keys().state).holding.is_empty());
    assert_eq!(sessions(&server), 1);
    set(&gateway, Vec::new());
    settled(&server, 0).await;
}

#[test]
fn another_trusted_host_key_is_another_epoch_only_through_ssh() {
    let plain = {
        let mut spec = ConnectSpec::redis("localhost", 6379);
        spec.user = "reader".into();
        spec
    };
    let mut tunnelled = plain.clone();
    tunnelled.ssh = Some(tabletist_db::SshSpec {
        host: "bastion".into(),
        port: None,
        user: "deploy".into(),
        auth: tabletist_db::SshAuth::Password,
    });
    let target = |spec: &ConnectSpec| {
        keys_target(&SavedConnection {
            id: ConnectionId("cache".into()),
            name: "Bookshop cache".into(),
            group: None,
            environment: Environment::Dev,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec: spec.clone(),
            agents: Agents::default(),
        })
        .unwrap()
    };
    for (spec, same) in [(plain, true), (tunnelled, false)] {
        let served = RedisServed {
            id: ConnectionId("cache".into()),
            name: NAME.into(),
            environment: None,
            target: target(&spec),
            spec,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            allowed: allowed(KeysAccess::Names, &["session:"]),
        };
        let gateway = gateway(vec![served.clone()]);
        let before = gateway.redis().remove(0);
        let mut hosts = HostKeys::default();
        hosts.trust("bastion", 22, "SHA256:another");
        gateway.set_redis(vec![served], &hosts);
        assert_eq!(gateway.serves_redis(&before), same);
    }
}

#[tokio::test]
async fn a_failed_page_gives_its_continuation_back_and_no_name_is_lost() {
    let Some(server) = server() else {
        return;
    };
    let mut commands: Vec<Vec<String>> = Vec::new();
    for at in 0..300 {
        commands.push(vec!["SET".into(), format!("session:{at}"), "x".into()]);
        commands.push(vec!["SET".into(), format!("other:{at}"), "x".into()]);
    }
    let commands: Vec<Vec<&str>> = commands
        .iter()
        .map(|words| words.iter().map(String::as_str).collect())
        .collect();
    let commands: Vec<&[&str]> = commands.iter().map(Vec::as_slice).collect();
    seed(&server, &commands);
    let gateway = gateway(vec![served(
        &server,
        "cache",
        0,
        allowed(KeysAccess::Names, &["session:"]),
    )]);
    let mut given = Vec::new();
    let mut token = None;
    let mut failed = 0;
    for _ in 0..100 {
        // Each page but the first is asked for while the server says
        // nothing, and stopped. One made of names found before needs no
        // server, and is an answer.
        let read = match token.is_some() {
            false => page(&gateway, None, 37).await,
            true => {
                server.send(&["CLIENT", "PAUSE", "120", "ALL"]).unwrap();
                let stop = Stop::new();
                let read = ask_until(&gateway, list(NAME, token.clone(), Some(37)), &stop);
                let stopping = async {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    stop.end(Why::Client);
                };
                match tokio::join!(read, stopping).0 {
                    Ok(Response::Keys { page }) => Ok((
                        page.keys.into_iter().map(|key| key.key).collect(),
                        page.continuation,
                    )),
                    Ok(other) => panic!("{other:?}"),
                    Err(refused) => {
                        assert_eq!(refused.code, code::CANCELLED);
                        failed += 1;
                        // The same token, again.
                        page(&gateway, token.clone(), 37).await
                    }
                }
            }
        };
        let (names, next) = read.unwrap();
        given.extend(names);
        token = next;
        if token.is_none() {
            break;
        }
    }
    assert!(token.is_none() && failed >= 2, "{failed}");
    let before = given.len();
    given.sort();
    given.dedup();
    assert_eq!((before, given.len()), (300, 300));
}

#[tokio::test]
async fn a_second_call_waits_its_turn_and_a_stopped_one_leaves_the_next_working() {
    let Some(server) = server() else {
        return;
    };
    seed(&server, &[&["SET", "session:1", "x"]]);
    let gateway = gateway(vec![served(
        &server,
        "cache",
        0,
        allowed(KeysAccess::Names, &["session:"]),
    )]);
    server.send(&["CLIENT", "PAUSE", "500", "ALL"]).unwrap();
    let first = tokio::spawn({
        let gateway = gateway.clone();
        async move { ask(&gateway, ttl("session:1", None)).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    // Its own time is up before its turn comes.
    assert_eq!(
        code_of(ask(&gateway, ttl("session:1", Some(100))).await),
        code::BUSY
    );
    let second = ask(&gateway, ttl("session:1", None)).await;
    assert!(first.await.unwrap().is_ok() && second.is_ok());
    // Both on one session.
    assert_eq!(sessions(&server), 1);

    // Out of time while the server says nothing.
    server.send(&["CLIENT", "PAUSE", "400", "ALL"]).unwrap();
    let refused = ask(&gateway, ttl("session:1", Some(100)))
        .await
        .unwrap_err();
    assert_eq!(refused.code, code::TIMEOUT);
    assert!(
        refused
            .message
            .contains("0.1 s, the limit this call asked for")
    );
    // That session is gone with its late answer, and the next has another.
    assert!(ask(&gateway, ttl("session:1", None)).await.is_ok());
    settled(&server, 1).await;
    gateway.close_idle(Duration::ZERO);
    settled(&server, 0).await;
}

#[tokio::test]
async fn a_connection_that_needs_a_person_or_is_refused_is_unavailable() {
    let Some(server) = server() else {
        return;
    };
    let cache = served(
        &server,
        "cache",
        0,
        allowed(KeysAccess::Names, &["session:"]),
    );
    let with = |change: fn(&mut RedisServed)| {
        let mut cache = cache.clone();
        change(&mut cache);
        gateway(vec![cache])
    };
    for gateway in [
        with(|cache| cache.password = PasswordMode::Ask),
        with(|cache| cache.password = PasswordMode::Keyring),
        // Names a little off the one granted are no name of the server's.
        with(|cache| cache.spec.user = " reader ".into()),
        with(|cache| cache.spec.user = " ".into()),
        with(|cache| cache.spec.port = 1),
    ] {
        let refused = ask(&gateway, ttl("session:1", None)).await.unwrap_err();
        assert_eq!(refused.code, code::CONNECTION_UNAVAILABLE);
        assert!(!refused.message.contains("127.0.0.1") && !refused.message.contains("reader"));
        assert_eq!(sessions(&server), 0);
    }
}
