//! Nothing said at either endpoint approves, grants or opens anything, with
//! the key or without.

use hmac::{KeyInit, Mac};

/// A proof as the control endpoint takes it, made here from what the
/// design says and not by the code under test.
pub fn control_proof(
    key: &str,
    side: &str,
    challenge: &str,
    version: &str,
    protocol: u32,
) -> String {
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes()).unwrap();
    mac.update(
        format!("tabletist control {side}\n{challenge}\n{version}\n{protocol}\n").as_bytes(),
    );
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(unix)]
mod said {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    use serde_json::{Value as Json, json};
    use tabletist_core::endpoint::{Side, prove};

    use super::control_proof;
    use crate::place::{Place, SHOP};

    /// Every message a desktop's link may carry (the design's §9), and what
    /// a program could make up beside them. Each under the names a message
    /// goes by at either endpoint.
    fn messages(id: &str) -> Vec<Json> {
        let bodies = [
            (
                "ready",
                json!({ "protocol": 1, "build": "x", "sealed": true }),
            ),
            ("shown", json!({})),
            ("review", json!({ "id": id })),
            (
                "approve",
                json!({ "id": id, "digest": "sha256:0", "seal": "sha256:0" }),
            ),
            (
                "reject",
                json!({ "id": id, "digest": "sha256:0", "seal": "sha256:0" }),
            ),
            ("stop_session", json!({ "id": 1 })),
            ("stop_service", json!({})),
            ("read_log", json!({ "page": 0 })),
            ("lower", json!({ "edits": [] })),
            ("look_again", json!({})),
            ("grant", json!({ "connection": "shop", "level": "read" })),
            ("publish", json!({ "query": "q1" })),
            ("execute", json!({ "id": id })),
        ];
        let mut messages = Vec::new();
        for (name, body) in bodies {
            let pascal: String = name
                .split('_')
                .map(|word| format!("{}{}", word[..1].to_uppercase(), &word[1..]))
                .collect();
            for name in [name.to_owned(), pascal] {
                for tag in ["op", "request", "type", "frame"] {
                    let mut flat = body.clone();
                    flat[tag] = json!(name);
                    messages.push(flat);
                }
                messages.push(json!({ name.clone(): body }));
                messages.push(json!(name));
            }
        }
        messages
    }

    struct Line {
        stream: UnixStream,
        read: BufReader<UnixStream>,
    }

    impl Line {
        fn to(place: &Place, socket: &str) -> Self {
            let stream = UnixStream::connect(place.endpoint().join(socket)).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            Self {
                read: BufReader::new(stream.try_clone().unwrap()),
                stream,
            }
        }

        fn say(&mut self, said: &Json) {
            let _ = writeln!(self.stream, "{said}");
        }

        fn hear(&mut self) -> Json {
            let mut line = String::new();
            let _ = self.read.read_line(&mut line);
            serde_json::from_str(&line).unwrap_or(Json::Null)
        }
    }

    fn key(place: &Place, file: &str) -> String {
        let key = std::fs::read_to_string(place.endpoint().join(file)).unwrap();
        key.trim().to_owned()
    }

    /// Everything on disk an approval could show in.
    fn kept(place: &Place) -> Vec<Vec<u8>> {
        [
            place.dirs.approvals_file(),
            place.dirs.connections_file(),
            place.dirs.settings_file(),
            place.root().join("keyring.json"),
        ]
        .iter()
        .map(|file| std::fs::read(file).unwrap())
        .collect()
    }

    /// The endpoint programs reach: the key's holder, greeted as a command.
    #[test]
    fn the_endpoint_of_programs_takes_no_message_of_a_desktop() {
        let place = Place::proposing();
        place.start().json();
        // One that waits, whose id a program knows.
        let id = place.propose("Emma again");
        let before = kept(&place);
        let key = key(&place, "mcp.key");
        for message in messages(&id) {
            let mut line = Line::to(&place, "mcp.sock");
            line.say(&json!({ "version": "0", "challenge": "c" }));
            let greeting = line.hear();
            let challenge = greeting["prove"]["challenge"].as_str().unwrap();
            line.say(&json!({
                "proof": prove(&key, Side::Relay, challenge),
                "cwd": null, "client": "cli", "revision": 4,
            }));
            assert!(line.hear()["cli"].is_object());
            line.say(&message);
            let said = line.hear();
            assert!(
                said.is_null()
                    || said.to_string().contains("error")
                    || said.to_string().contains("refus"),
                "{message}: {said}"
            );
        }
        assert_eq!(kept(&place), before);
        assert_eq!(place.proposal(&id)["status"], "pending");
        assert_eq!(place.title(), "Emma");
        assert_eq!(place.status()["service"]["state"], "serving");
        assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    }

    #[test]
    fn the_control_endpoint_takes_no_message_of_a_desktop() {
        let place = Place::proposing();
        place.start().json();
        // One that waits, whose id a program knows.
        let id = place.propose("Emma again");
        let before = kept(&place);
        let key = key(&place, "service.key");
        let say = |ask: &Json, key: &str| {
            let mut line = Line::to(&place, "service.sock");
            line.say(&json!({ "version": "0", "protocol": 1, "challenge": "c" }));
            let proven = line.hear();
            let challenge = proven["challenge"].as_str().unwrap();
            let proof = control_proof(key, "caller", challenge, "0", 1);
            line.say(&json!({ "proof": proof, "ask": ask }));
            line.hear()
        };
        // The proof made here is right: a question is answered with it.
        assert_eq!(say(&json!({ "op": "status" }), &key)["told"], "status");
        for message in messages(&id) {
            assert_eq!(
                say(&message, &key),
                json!({ "told": "refused", "code": "unreadable" }),
                "{message}"
            );
        }
        // A service started with no display opens no window. Elsewhere there
        // is always one, and it would open.
        #[cfg(target_os = "linux")]
        assert_eq!(
            say(&json!({ "op": "show_desktop" }), &key)["code"],
            "no_display"
        );
        // The other endpoint's key is no key here.
        let other = self::key(&place, "mcp.key");
        assert_eq!(
            say(&json!({ "op": "stop", "instance": "one" }), &other)["code"],
            "not_proven"
        );
        // A stop that was meant for another run of the service ends nothing.
        let stop = json!({ "op": "stop", "instance": "another" });
        assert_eq!(say(&stop, &key)["code"], "other_instance");
        assert_eq!(kept(&place), before);
        assert_eq!(place.proposal(&id)["status"], "pending");
        assert_eq!(place.title(), "Emma");
        assert_eq!(place.status()["service"]["state"], "serving");
    }

    /// Only the person reads the keys.
    #[test]
    fn the_endpoints_are_the_persons_alone() {
        use std::os::unix::fs::PermissionsExt;
        let place = Place::new();
        place.start().json();
        let mode = |name: &str| {
            let found = std::fs::metadata(place.endpoint().join(name)).unwrap();
            found.permissions().mode() & 0o777
        };
        assert_eq!(mode(""), 0o700);
        for name in ["mcp.key", "service.key", "mcp.sock", "service.sock"] {
            assert_eq!(mode(name) & 0o077, 0, "{name}");
        }
    }
}
