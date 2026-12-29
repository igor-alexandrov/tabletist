use super::*;

/// A service in a directory of its own that answers `Status` with nothing
/// under way, and keeps what it was asked.
struct Played {
    dir: tempfile::TempDir,
    asked: Arc<std::sync::Mutex<Vec<Ask>>>,
    listening: Listening,
}

fn status() -> Status {
    Status {
        instance: "one".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        protocol: PROTOCOL,
        state: State::Serving,
        why: None,
        started_at: 1,
        sessions: 0,
        calls: 0,
        proposals_pending: 0,
        proposals_executing: 0,
        desktops: 0,
        review_available: false,
        review_why: Some(ReviewCode::NotSupported),
        withdrawal_unsaved: false,
    }
}

fn play() -> Played {
    let dir = tempfile::tempdir().unwrap();
    let owner = Arc::new(Owner::take(dir.path()).unwrap());
    let (questions, mut heard) = mpsc::channel::<Question>(8);
    let listening = listen(owner, questions).unwrap();
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Some(question) = heard.recv().await {
            kept.lock().unwrap().push(question.ask);
            let _ = question.answer.send(Told::Status(status()));
        }
    });
    Played {
        dir,
        asked,
        listening,
    }
}

impl Played {
    fn asked(&self) -> Vec<Ask> {
        self.asked.lock().unwrap().clone()
    }

    /// Says `line` in place of the caller's second one, its proof made with
    /// `key` where it has `PROOF` in it, and reads the answer.
    async fn say(&self, line_of: &str, key: Option<&str>) -> serde_json::Value {
        let mut stream = reach::connect_in_turn(self.dir.path(), &NAMES)
            .await
            .unwrap();
        let hello = Hello {
            version: "0".into(),
            protocol: PROTOCOL,
            challenge: endpoint::new_nonce(),
        };
        stream.write_all(&endpoint::line_of(&hello)).await.unwrap();
        let proven: Proven = line(&mut stream).await.unwrap();
        let own = std::fs::read_to_string(self.dir.path().join(NAMES.key)).unwrap();
        let proof = prove(
            key.unwrap_or(&own),
            Side::Caller,
            &proven.challenge,
            "0",
            PROTOCOL,
        );
        let said = format!("{}\n", line_of.replace("PROOF", &proof));
        // Refused half way where it is too long.
        let _ = stream.write_all(said.as_bytes()).await;
        line(&mut stream).await.unwrap_or_default()
    }
}

#[tokio::test]
async fn a_question_with_the_key_is_answered() {
    let service = play();
    assert_eq!(
        ask(service.dir.path(), Ask::Status {}).await,
        Ok(Told::Status(status()))
    );
    assert_eq!(service.asked(), [Ask::Status {}]);
}

#[tokio::test]
async fn nothing_but_the_four_questions_is_taken() {
    let service = play();
    let refused = |code: &str| serde_json::json!({ "told": "refused", "code": code });
    // What a desktop's link will say, a program's request, and a question
    // with something beside it: none of them is one.
    for said in [
        r#"{"proof":"PROOF","ask":{"op":"approve","id":"prop_1","digest":"sha256:0"}}"#,
        r#"{"proof":"PROOF","ask":{"op":"reject","id":"prop_1"}}"#,
        r#"{"proof":"PROOF","ask":{"op":"grant","connection":"c1"}}"#,
        r#"{"proof":"PROOF","ask":{"op":"look_again"}}"#,
        r#"{"proof":"PROOF","ask":{"op":"status","verbose":true}}"#,
        r#"{"proof":"PROOF","ask":{"op":"show_desktop","proposal":"prop_1"}}"#,
        r#"{"proof":"PROOF","ask":{"op":"stop","instance":"one"},"force":true}"#,
        // Which run it is to end is said, or it ends none.
        r#"{"proof":"PROOF","ask":{"op":"stop"}}"#,
        r#"{"proof":"PROOF","ask":{"op":"stop_if_idle"}}"#,
        r#"{"proof":"PROOF","ask":{"op":"stop_if_idle","instance":"one","force":true}}"#,
        r#"{"proof":"PROOF"}"#,
        r#"{"proof":"PROOF","ask":"status"}"#,
    ] {
        assert_eq!(
            service.say(said, None).await,
            refused("unreadable"),
            "{said}"
        );
    }
    assert_eq!(service.asked(), []);
}

#[tokio::test]
async fn a_caller_without_the_key_is_told_nothing() {
    let service = play();
    let stop = r#"{"proof":"PROOF","ask":{"op":"stop","instance":"one"}}"#;
    let not_proven = serde_json::json!({ "told": "refused", "code": "not_proven" });
    assert_eq!(service.say(stop, Some("another")).await, not_proven);
    // Without it, whether the question reads is not said either.
    for said in [
        r#"{"proof":"","ask":{"op":"stop","instance":"one"}}"#,
        r#"{"ask":{"op":"stop","instance":"one"}}"#,
        r#"{"proof":"","ask":{"op":"approve"}}"#,
        "stop",
    ] {
        assert_eq!(service.say(said, None).await, not_proven, "{said}");
    }
    assert_eq!(service.asked(), []);
}

/// The proofs of one endpoint are no use at the other, whichever key they
/// were made with.
#[test]
fn the_proofs_are_not_those_of_the_endpoint_programs_reach() {
    let mut proofs = std::collections::HashSet::new();
    for side in [Side::Service, Side::Caller] {
        assert!(proofs.insert(prove("key", side, "challenge", "1", 1)));
        // Another version or protocol is another proof.
        assert!(proofs.insert(prove("key", side, "challenge", "1", 11)));
        assert!(proofs.insert(prove("key", side, "challenge", "2", 1)));
    }
    for side in [endpoint::Side::App, endpoint::Side::Relay] {
        assert!(proofs.insert(endpoint::prove("key", side, "challenge")));
    }
}

#[tokio::test]
async fn a_line_too_long_is_refused_and_the_next_question_answered() {
    let service = play();
    let long = format!(
        r#"{{"proof":"PROOF","ask":{{"op":"status"}},"x":"{}"}}"#,
        "x".repeat(MAX_LINE)
    );
    let told = service.say(&long, None).await;
    // The refusal, or a connection closed on the rest of the line.
    assert!(told.is_null() || told["code"] == "unreadable", "{told}");
    assert!(ask(service.dir.path(), Ask::Status {}).await.is_ok());
    assert_eq!(service.asked(), [Ask::Status {}]);
}

/// Connections that say nothing hold no more places than there are, and
/// for no longer than one may take.
#[tokio::test(start_paused = true)]
async fn silent_connections_do_not_keep_a_question_out_for_long() {
    let service = play();
    let mut silent = Vec::new();
    let places = Arc::clone(&service.listening.places);
    for taken in 1..=MAX_CONNECTIONS {
        // The clock stands still, and what the system does takes real time:
        // a sleep here would let the first ones' time pass.
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let waits = async || {
            assert!(std::time::Instant::now() < deadline, "place {taken}");
            std::thread::sleep(Duration::from_millis(1));
            tokio::task::yield_now().await;
        };
        silent.push(loop {
            match reach::connect(service.dir.path(), &NAMES).await {
                Ok(stream) => break stream,
                // Windows, until the service has its next instance made.
                Err(error) if cfg!(windows) && error.raw_os_error() == Some(231) => waits().await,
                Err(error) => panic!("{error}"),
            }
        });
        while places.available_permits() > MAX_CONNECTIONS - taken {
            waits().await;
        }
    }
    assert_eq!(places.available_permits(), 0, "every place is taken");
    // The caller's own time is the same: the second try finds a place. More
    // ask than Windows has an instance for: none is told that nothing runs.
    let mut answered = 0;
    for _ in 0..3 {
        let one = || ask(service.dir.path(), Ask::Status {});
        for told in <[_; 3]>::from(tokio::join!(one(), one(), one())) {
            match told {
                Ok(Told::Status(_)) => answered += 1,
                other => assert_eq!(other, Err(Untold::NoAnswer)),
            }
        }
        if answered > 0 {
            break;
        }
    }
    assert!(answered > 0);
    drop(silent);
}

#[tokio::test]
async fn another_protocol_is_told_before_anything_is_asked() {
    let service = play();
    assert_eq!(
        ask_as(
            service.dir.path(),
            Ask::Stop {
                instance: "one".into()
            },
            PROTOCOL + 1
        )
        .await,
        Err(Untold::Incompatible {
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL,
        })
    );
    assert_eq!(service.asked(), []);
}

#[tokio::test]
async fn files_left_behind_answer_nothing_and_stay() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        ask(dir.path(), Ask::Status {}).await,
        Err(Untold::NotRunning)
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let service = play();
    let at = service.dir.path().to_owned();
    // As a killed service leaves them: the socket is there, and nobody
    // listens.
    #[cfg(unix)]
    {
        let left = dir.path().join(NAMES.socket);
        drop(std::os::unix::net::UnixListener::bind(&left).unwrap());
        assert_eq!(
            ask(dir.path(), Ask::Status {}).await,
            Err(Untold::NotRunning)
        );
        assert!(left.exists());
    }
    // One that ended in order leaves none.
    drop(service.listening);
    assert!(!at.join(NAMES.key).exists());
    assert!(!at.join(NAMES.socket).exists());
    assert!(!at.join(NAMES.pipe).exists());
}

/// What a program from before the guarded question reads and writes, as it
/// was then: it understands a stop's answer, and cannot read the question.
#[test]
fn a_program_from_before_the_guarded_question_is_understood_and_understands() {
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(tag = "told", rename_all = "snake_case")]
    enum OldTold {
        Stopping {
            instance: String,
            sessions: u32,
            discarded: u32,
            executing: u32,
        },
    }
    #[derive(Debug, Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
    enum OldAsk {
        Stop {
            #[allow(dead_code)]
            instance: String,
        },
    }
    let now = Told::Stopping {
        instance: "one".into(),
        sessions: 1,
        discarded: 2,
        executing: 3,
        desktops: 4,
    };
    let old: OldTold = serde_json::from_str(&serde_json::to_string(&now).unwrap()).unwrap();
    let expected = OldTold::Stopping {
        instance: "one".into(),
        sessions: 1,
        discarded: 2,
        executing: 3,
    };
    assert_eq!(old, expected);
    let told = r#"{"told":"stopping","instance":"one","sessions":1,"discarded":0,"executing":0}"#;
    let told: Told = serde_json::from_str(told).unwrap();
    assert!(
        matches!(told, Told::Stopping { desktops: 0, .. }),
        "{told:?}"
    );
    let instance = "one".to_owned();
    let stop = serde_json::to_string(&Ask::Stop {
        instance: instance.clone(),
    });
    assert!(serde_json::from_str::<OldAsk>(&stop.unwrap()).is_ok());
    let guarded = serde_json::to_string(&Ask::StopIfIdle { instance });
    assert!(serde_json::from_str::<OldAsk>(&guarded.unwrap()).is_err());
}
