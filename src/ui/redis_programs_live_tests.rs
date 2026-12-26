//! Redis keys for programs, end to end and through the person: what the
//! editor asks and its confirmation keeps, less what the administrator
//! takes away, is what the built `tabletist` program reads of a real
//! server, through the app's own endpoint and backend. Nothing here tells
//! the backend what to serve: the app does, from its record, which the
//! test's own keyring anchors.
//!
//! Each test starts a `redis-server` of its own, and prints "skipped" and
//! passes where there is none.

use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tabletist_db::fixtures::redis_server::TestServer;
use tabletist_db::redis::restricted::PROGRAM_READS;

use crate::agents_shown::Raised;
use crate::backend::{Backend, Waker};
use crate::connections::ConnectionId;
use crate::managed::Managed;
use crate::model::{Action, ConnectionForm, Dialog};
use crate::secrets::Keyring;
use crate::testing::Harness;
use crate::theme::Look;

const WAIT: Duration = Duration::from_secs(30);
const CACHE: &str = "Bookshop cache · dev";
const CONFIRM: &str = "Let programs read these keys";

/// The app over a server whose `reader` may read every key: what programs
/// are not told is held back by the app, not by Redis.
struct Live {
    program: std::path::PathBuf,
    harness: Harness,
    id: ConnectionId,
    server: TestServer,
}

impl Live {
    /// The app with programmatic access on and kept, `managed` over it,
    /// and a Redis connection that asks for nothing yet. `None` without a
    /// server to start.
    fn start(look: Look, managed: Managed) -> Option<Self> {
        let server = TestServer::start(&[])?;
        for key in [
            "session:1",
            "session:2",
            "session:admin",
            "cart:1",
            "secret:1",
        ] {
            server.send(&["SET", key, "ada"]).unwrap();
        }
        let rights: Vec<String> = PROGRAM_READS
            .iter()
            .map(|name| format!("+{}", name.to_lowercase()))
            .collect();
        let mut rule = vec!["ACL", "SETUSER", "reader", "reset", "on", "nopass", "~*"];
        rule.extend(rights.iter().map(String::as_str));
        server.send(&rule).unwrap();

        let program = super::proposals_live_tests::program();
        let backend = Backend::start_with(Waker::default(), Keyring::memory());
        let mut harness = Harness::with_backend(egui::vec2(1280.0, 800.0), backend);
        harness.set_look(look);
        harness.app.managed = managed;
        let mut saved = crate::testing::bookshop_cache();
        saved.spec.host = "127.0.0.1".into();
        saved.spec.port = server.port;
        saved.spec.user = "reader".into();
        let id = saved.id.clone();
        harness.app.connections.upsert(saved);
        harness.app.settings.mcp_enabled = true;
        assert!(harness.run_until(WAIT, |app| app.approvals.loaded));
        harness.app.check_agents();
        harness.app.serve_agents();
        harness.settle();
        assert_eq!(harness.app.held_shown(), [Raised::Server]);
        harness
            .app
            .apply(Action::KeepAgentChanges(vec![Raised::Server]));
        let mut live = Self {
            program,
            harness,
            id,
            server,
        };
        live.written();
        // Until the app answers its endpoint.
        let deadline = Instant::now() + WAIT;
        while live.run(&["connections"]).0 != Some(0) {
            assert!(Instant::now() < deadline, "the app does not answer");
        }
        Some(live)
    }

    /// Until nothing is on its way to the record.
    fn written(&mut self) {
        let done = self
            .harness
            .run_until(WAIT, |app| !app.approvals.writing() && app.agents_on());
        assert!(done, "the approval is not written");
    }

    /// Runs `tabletist` on the app's endpoint, the app drawing meanwhile:
    /// its exit code, and the JSON it wrote.
    fn run(&mut self, arguments: &[&str]) -> (Option<i32>, Value) {
        let child = Process::new(&self.program)
            .args(arguments)
            .args(["--format", "json", "--endpoint"])
            .arg(self.harness.app.dirs.agents_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let waiting = std::thread::spawn(move || child.wait_with_output().unwrap());
        let deadline = Instant::now() + WAIT;
        while !waiting.is_finished() {
            assert!(Instant::now() < deadline, "tabletist did not end");
            self.harness.frame(Vec::new());
            std::thread::sleep(Duration::from_millis(5));
        }
        let output = waiting.join().unwrap();
        let said = match output.stdout.is_empty() {
            true => &output.stderr,
            false => &output.stdout,
        };
        (
            output.status.code(),
            serde_json::from_slice(said).unwrap_or_default(),
        )
    }

    /// The keys programs list, by name, in order.
    fn listed(&mut self) -> Vec<String> {
        let (code, page) = self.run(&["keys", CACHE]);
        assert_eq!(code, Some(0), "{page}");
        assert_eq!(page["complete"], true, "{page}");
        let mut keys: Vec<String> = page["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|key| key["key"].as_str().unwrap().to_owned())
            .collect();
        keys.sort();
        keys
    }

    /// Programs are not told of the connection, and read nothing of it.
    fn assert_nothing_served(&mut self, when: &str) {
        let (code, connections) = self.run(&["connections"]);
        assert_eq!(code, Some(0), "{when}: {connections}");
        assert_eq!(connections["connections"], json!([]), "{when}");
        for words in [
            &["keys", CACHE][..],
            &["ttl", CACHE, "session:1"],
            &["inspect", CACHE, "session:1"],
        ] {
            let (code, said) = self.run(words);
            assert_ne!(code, Some(0), "{when}: {words:?}: {said}");
            assert_eq!(
                said["error"]["code"], "unknown_connection",
                "{when}: {words:?}: {said}"
            );
        }
    }

    /// Programs read what `key` is, and nothing it holds.
    fn assert_only_names(&mut self, key: &str) {
        let (code, read) = self.run(&["inspect", CACHE, key]);
        assert_eq!(code, Some(0), "{read}");
        assert_eq!(read["type"], "string", "{read}");
        assert!(read["preview"].is_null(), "{read}");
        assert!(!read.to_string().contains("ada"), "{read}");
    }

    fn form(&mut self) -> &mut ConnectionForm {
        match &mut self.harness.app.dialog {
            Some(Dialog::Connection(form)) => form,
            _ => panic!("the connection dialog is open"),
        }
    }

    fn edit(&mut self) {
        self.harness.app.apply(Action::EditAgents {
            conn: self.id.clone(),
            allow: false,
        });
        self.harness.settle();
        self.harness.settle();
    }

    /// Asks for `level` under `prefixes` too, in the editor, and saves.
    fn ask(&mut self, level: &str, prefixes: &[&str]) {
        self.edit();
        let look = self.harness.app.look;
        self.harness.click(&look.label(level));
        for prefix in prefixes {
            self.form().programs_keys.typed = (*prefix).into();
            self.harness.settle();
            self.harness.click(&look.label("Add prefix"));
        }
        self.save();
    }

    fn save(&mut self) {
        self.harness
            .app
            .apply(Action::SaveConnection { connect: false });
        self.harness.settle();
    }

    /// The confirmation is up, once what the save took back is written.
    fn confirmation(&mut self) {
        let up = self.harness.run_until(WAIT, |app| {
            matches!(app.dialog, Some(Dialog::ConfirmKeys(_)))
        });
        assert!(up, "nothing is asked");
    }
}

fn policy(rule: &str) -> Managed {
    Managed::parse(
        std::path::Path::new("/etc/tabletist/managed.toml"),
        &format!(
            "version = 1\n[[rules]]\nname = \"Cache\"\nmatch = {{ driver = \"redis\" }}\n{rule}\n"
        ),
        true,
    )
}

#[test]
fn only_what_is_confirmed_reaches_programs_and_less_or_none_takes_it_back() {
    let Some(mut live) = Live::start(Look::standard(), Managed::None) else {
        return;
    };
    live.assert_nothing_served("nothing asked");

    // Asked, and not confirmed: by Cancel, and by Keep of all that is held.
    live.ask("Names and values", &["session:", "cart:"]);
    live.confirmation();
    live.assert_nothing_served("the confirmation open");
    live.harness.click("Cancel");
    live.assert_nothing_served("cancelled");
    let held = live.harness.app.held_shown();
    live.harness.app.apply(Action::KeepAgentChanges(held));
    live.written();
    live.assert_nothing_served("kept");

    // Confirmed, and anchored: exactly that.
    live.harness.app.apply(Action::ReviewAccess);
    live.harness
        .click("Review the keys of Bookshop cache · dev…");
    live.confirmation();
    live.harness.click(CONFIRM);
    live.written();
    assert_eq!(
        live.harness.app.approvals.authority(),
        crate::approvals::Authority::Anchored
    );
    assert_eq!(
        live.listed(),
        ["cart:1", "session:1", "session:2", "session:admin"]
    );
    let (code, read) = live.run(&["inspect", CACHE, "session:1"]);
    assert_eq!(
        (code, &read["preview"]["string"]["value"]),
        (Some(0), &json!("ada"))
    );
    let (code, refused) = live.run(&["inspect", CACHE, "secret:1"]);
    assert_eq!(code, Some(5));
    assert_eq!(refused["error"]["code"], "key_not_allowed");

    // Narrowed in the editor: in force with the save, nothing asked.
    live.edit();
    let look = live.harness.app.look;
    live.harness.click("Remove \"cart:\"");
    live.harness.click(&look.label("Names"));
    live.save();
    assert!(live.harness.app.dialog.is_none());
    assert_eq!(live.listed(), ["session:1", "session:2", "session:admin"]);
    let (_, refused) = live.run(&["ttl", CACHE, "cart:1"]);
    assert_eq!(refused["error"]["code"], "key_not_allowed");
    live.assert_only_names("session:1");
    live.written();

    // Widened by an edit of the file: held, and the rest goes on.
    let mut saved = live.harness.app.connections.get(&live.id).unwrap().clone();
    saved.agents.keys = Some(
        serde_json::from_value(json!({
            "access": "values", "prefixes": ["secret:", "session:"],
            "limits": saved.agents.keys.unwrap().limits,
        }))
        .unwrap(),
    );
    live.harness.app.connections.upsert(saved);
    live.harness.app.check_agents();
    live.harness.app.send_agents_policy();
    assert_eq!(live.listed(), ["session:1", "session:2", "session:admin"]);
    live.assert_only_names("session:1");

    // Turned off: nothing from the next call on, and on again is asked.
    live.edit();
    live.harness.click(&look.label("Off"));
    live.save();
    live.assert_nothing_served("turned off");
    live.written();
    live.ask("Names", &[]);
    live.confirmation();
    live.assert_nothing_served("on again");
    live.harness.click(CONFIRM);
    live.written();
    assert_eq!(live.listed().len(), 4);

    // Deleted: gone.
    let id = live.id.clone();
    live.harness.app.apply(Action::DeleteConnection(id));
    live.assert_nothing_served("deleted");
}

#[test]
fn an_administrators_rule_lowers_what_the_person_confirms() {
    // Names only, and under a prefix inside the person's.
    let managed = policy("redis_access_max = \"names\"\nredis_prefixes = [\"session:a\"]");
    let Some(mut live) = Live::start(Look::omarchy(), managed) else {
        return;
    };
    live.ask("Names and values", &["session:", "cart:"]);
    live.confirmation();
    live.harness.click(CONFIRM);
    live.written();
    assert_eq!(live.listed(), ["session:admin"]);
    live.assert_only_names("session:admin");
    for (words, code) in [
        (["ttl", CACHE, "session:1"], "key_not_allowed"),
        (["ttl", CACHE, "cart:1"], "key_not_allowed"),
    ] {
        let (exit, refused) = live.run(&words);
        assert_eq!(
            (exit, &refused["error"]["code"]),
            (Some(5), &json!(code)),
            "{words:?}"
        );
    }
    // The rule lifted gives no more than was confirmed.
    live.harness.app.managed = Managed::None;
    live.harness.app.send_agents_policy();
    assert_eq!(live.listed(), ["session:admin"]);
    // One that lets nothing through, and a policy that does not read, take
    // all of it away.
    for managed in [
        policy("redis_access_max = \"off\""),
        Managed::Unreadable {
            path: "/etc/tabletist/managed.toml".into(),
            problem: "line 3 is no rule".into(),
        },
    ] {
        live.harness.app.managed = managed;
        live.harness.app.send_agents_policy();
        let (code, said) = live.run(&["keys", CACHE]);
        assert_ne!(code, Some(0), "{said}");
        assert!(said["keys"].is_null(), "{said}");
    }
    // Redis itself was only read.
    assert_eq!(live.server.send(&["DBSIZE"]).unwrap(), "5");
}

#[test]
fn a_grant_reaches_only_the_database_it_was_confirmed_for() {
    let Some(mut live) = Live::start(Look::macos(), Managed::None) else {
        return;
    };
    live.ask("Names", &["session:"]);
    live.confirmation();
    live.harness.click(CONFIRM);
    live.written();
    assert_eq!(live.listed().len(), 3);
    // The same connection on another database: nothing until it is asked
    // and confirmed again.
    live.edit();
    live.form().redis_database = 1;
    live.save();
    live.confirmation();
    live.assert_nothing_served("another database");
    live.harness.click(CONFIRM);
    live.written();
    assert_eq!(live.listed(), Vec::<String>::new());
}
