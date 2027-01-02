//! Proposed changes end to end: the `tabletist` program a test built,
//! run as a process against the app's own endpoint; the app headless, with
//! its real backend and access server; programs let to propose by the
//! person's own confirmation in the app; and each approval made as the
//! person makes it, the box ticked and Approve clicked once it arms. No
//! request approves, and nothing here reaches past what the app does
//! (spec §2, §9, §12 and the plan's 5.5).
//!
//! SQLite, in a file of the test's own, always; PostgreSQL, MySQL and
//! MariaDB where TABLETIST_TEST_PG_URL or TABLETIST_TEST_MYSQL_URL names a
//! server of the tests' own (a table `orders_e2e` is made there afresh).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output, Stdio};
use std::time::{Duration, Instant};

use egui::Modifiers;
use egui::accesskit::Role;
use serde_json::Value;
use tabletist_access::proposals::{ProposalId, Status};

use crate::backend::{Backend, Waker};
use crate::connections::{AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection};
use crate::model::{Action, ConnTabId};
use crate::proposals::{AllowedTable, Limits, Operation, Proposals};
use crate::secrets::Keyring;
use crate::testing::{Harness, bounds, labels};

pub(super) const WAIT: Duration = Duration::from_secs(30);

/// A program already built, given whole: the test runs it and builds
/// nothing. The rpm's `%check` gives the one its `%build` made.
const PROGRAM_VARIABLE: &str = "TABLETIST_TEST_PROGRAM";

/// The `tabletist` program the tests run: the one [`PROGRAM_VARIABLE`]
/// names, or else this checkout's, in the profile the test was built in.
/// That one is built once a run through the cargo running the tests, so a
/// run of the library's tests alone (`cargo test --lib`) neither misses it
/// nor runs an older one. A test binary run without cargo takes the
/// program there: build it first with `cargo build --locked -p tabletist
/// --bin tabletist` and the test's profile.
pub(super) fn program() -> PathBuf {
    static BUILT: std::sync::OnceLock<Result<bool, String>> = std::sync::OnceLock::new();
    if let Some(given) = std::env::var_os(PROGRAM_VARIABLE) {
        return match given_program(Path::new(&given)) {
            Ok(program) => program,
            Err(why) => panic!("{PROGRAM_VARIABLE}: {why}"),
        };
    }
    let exe = std::env::current_exe().unwrap();
    let built = match built_in(&exe) {
        Ok(built) => built,
        Err(why) => panic!("{why}; name the program in {PROGRAM_VARIABLE}"),
    };
    let program = built
        .dir
        .join(format!("tabletist{}", std::env::consts::EXE_SUFFIX));
    match BUILT.get_or_init(|| build(&built)) {
        Ok(true) => {}
        Ok(false) => assert!(
            program.exists(),
            "{} is not built, and no cargo runs this test to build it: \
             cargo build --locked -p tabletist --bin tabletist --profile {}",
            program.display(),
            built.profile
        ),
        Err(why) => panic!("the tabletist program did not build: {why}"),
    }
    program
}

/// The program [`PROGRAM_VARIABLE`] names: a full path, to a file there.
fn given_program(given: &Path) -> Result<PathBuf, String> {
    if !given.is_absolute() {
        return Err(format!("{} is not a full path", given.display()));
    }
    if !given.is_file() {
        return Err(format!("{} is not a file", given.display()));
    }
    Ok(given.to_owned())
}

/// Where cargo put a test's program, and so the program it builds.
#[derive(Debug, PartialEq, Eq)]
struct Built {
    /// The target directory.
    target: PathBuf,
    /// The profile's folder in it, where its programs are.
    dir: PathBuf,
    /// The profile, as `--profile` names it.
    profile: String,
}

/// The target directory and profile of the test program at `exe`, in
/// either of cargo's layouts: `<target>/<profile>/deps/<test>`, or
/// `<target>/<profile>/build/<package>/<hash>/out/<test>` where the
/// intermediate files are kept apart by hash. The folder's name is not
/// the profile's for `dev` (`debug`).
fn built_in(exe: &Path) -> Result<Built, String> {
    let up = |path: &Path, steps: usize| {
        let mut at = Some(path);
        for _ in 0..steps {
            at = at.and_then(Path::parent);
        }
        at.map(Path::to_owned)
    };
    let name = |path: &Path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
    };
    let parent = up(exe, 1);
    let dir = match parent.as_deref().and_then(name).as_deref() {
        Some("deps") => up(exe, 2),
        Some("out") if up(exe, 4).as_deref().and_then(name).as_deref() == Some("build") => {
            up(exe, 5)
        }
        _ => None,
    }
    .ok_or_else(|| {
        format!(
            "{} is in no layout of cargo's this test knows",
            exe.display()
        )
    })?;
    let profile = match name(&dir).as_deref() {
        Some("debug") => "dev".to_owned(),
        Some(profile) => profile.to_owned(),
        None => return Err(format!("no profile in {}", dir.display())),
    };
    let target =
        up(&dir, 1).ok_or_else(|| format!("no target directory above {}", dir.display()))?;
    Ok(Built {
        target,
        dir,
        profile,
    })
}

/// Builds the program into `built`'s profile through the cargo running
/// this test: whether one runs it.
fn build(built: &Built) -> Result<bool, String> {
    let Some(cargo) = cargo(std::env::var_os("CARGO"), option_env!("CARGO")) else {
        return Ok(false);
    };
    let output = std::process::Command::new(cargo)
        .args(["build", "--locked", "-p", "tabletist", "--bin", "tabletist"])
        .args(["--profile", &built.profile, "--target-dir"])
        .arg(&built.target)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .map_err(|error| error.to_string())?;
    match output.status.success() {
        true => Ok(true),
        false => Err(String::from_utf8_lossy(&output.stderr).into_owned()),
    }
}

/// The cargo to build with: the one running the test (`cargo test` says
/// it at run time), or else the one that compiled it, where it is still
/// there; none for a test binary run on its own from elsewhere.
fn cargo(running: Option<std::ffi::OsString>, compiled: Option<&str>) -> Option<PathBuf> {
    running
        .map(PathBuf::from)
        .or_else(|| compiled.map(PathBuf::from).filter(|cargo| cargo.is_file()))
}

#[test]
fn the_cargo_that_builds_is_the_one_running_or_else_the_one_that_compiled() {
    let dir = tempfile::tempdir().unwrap();
    let compiled = dir.path().join("cargo");
    std::fs::write(&compiled, b"").unwrap();
    let compiled = compiled.to_str().unwrap();
    assert_eq!(
        cargo(Some("/run/cargo".into()), Some(compiled)),
        Some(PathBuf::from("/run/cargo"))
    );
    assert_eq!(cargo(None, Some(compiled)), Some(PathBuf::from(compiled)));
    let gone = dir.path().join("gone");
    assert_eq!(cargo(None, gone.to_str()), None);
    assert_eq!(cargo(None, None), None);
}

#[test]
fn the_program_is_found_beside_a_test_in_either_of_cargos_layouts() {
    let root = std::env::temp_dir().join("target");
    let built = |profile: &str, dir: &str| Built {
        target: root.clone(),
        dir: root.join(dir),
        profile: profile.into(),
    };
    let test = format!("tabletist-bf873ef292ca7625{}", std::env::consts::EXE_SUFFIX);
    assert_eq!(
        built_in(&root.join("debug").join("deps").join(&test)),
        Ok(built("dev", "debug"))
    );
    assert_eq!(
        built_in(&root.join("release").join("deps").join(&test)),
        Ok(built("release", "release"))
    );
    // As the rpm's %check runs it: the hash is no profile.
    let hashed = root
        .join("release-check")
        .join("build")
        .join("tabletist")
        .join("bf873ef292ca7625")
        .join("out")
        .join(&test);
    assert_eq!(
        built_in(&hashed),
        Ok(built("release-check", "release-check"))
    );
    let deep = root
        .join("debug")
        .join("build")
        .join("tabletist")
        .join("h")
        .join("out")
        .join(&test);
    assert_eq!(built_in(&deep), Ok(built("dev", "debug")));
    // Anywhere else, it is said, not guessed.
    for elsewhere in [
        root.join("debug").join(&test),
        root.join("debug").join("out").join(&test),
        root.join("release-check")
            .join("x")
            .join("tabletist")
            .join("h")
            .join("out")
            .join(&test),
    ] {
        assert!(built_in(&elsewhere).is_err(), "{}", elsewhere.display());
    }
}

#[test]
fn a_program_given_is_taken_only_whole_and_there() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir
        .path()
        .join(format!("tabletist{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&file, b"").unwrap();
    assert_eq!(given_program(&file), Ok(file.clone()));
    assert!(given_program(Path::new("tabletist")).is_err());
    assert!(given_program(&dir.path().join("missing")).is_err());
    assert!(given_program(dir.path()).is_err());
}

/// The app with programmatic access on, the Bookshop at Read, and
/// programs let to propose `operations` on `main.orders`, confirmed in
/// the app; a workspace open on it.
struct Live {
    /// The `tabletist` program, found (built where it must be) before the
    /// app starts and before any wait is timed: a first build can take
    /// longer than every wait together.
    program: PathBuf,
    harness: Harness,
    tab: ConnTabId,
    id: ConnectionId,
    /// The SQLite file, where it is one.
    database: PathBuf,
    /// The table proposed on.
    schema: String,
    table: String,
    _dir: tempfile::TempDir,
}

/// What a wait below found, where it ran out: the stage, and the app's
/// state of programmatic access, without a secret or a path.
fn access_state(app: &crate::app::App) -> String {
    format!(
        "approvals loaded {}, not verified because {:?}, session only {}, held {:?}, \
         writing {}, served {}, a notice {}",
        app.approvals.loaded,
        app.approvals.why,
        app.approvals.session_only,
        app.agents_held,
        app.approvals.asking.len(),
        app.agents_on(),
        app.notice.is_some()
    )
}

/// Turns the server on for the connection `id` at Read, as a person who
/// keeps the change: once the approvals are read (before that nothing is
/// held, and Keep finds nothing), with the server and its access held, and
/// until what was kept is written and in force. Each wait is bounded, and
/// says where it stopped.
pub(super) fn serve(harness: &mut Harness, id: &ConnectionId) {
    use crate::agents_shown::Raised;
    let loaded = harness.run_until(WAIT, |app| app.approvals.loaded);
    assert!(
        loaded,
        "the approvals were never read: {}",
        access_state(&harness.app)
    );
    harness.app.check_agents();
    harness.app.serve_agents();
    harness.settle();
    let held = harness.app.held_shown();
    let read = held
        .iter()
        .any(|raise| matches!(raise, Raised::Access { id: on, to: AgentAccess::Read } if on == id));
    assert!(
        held.contains(&Raised::Server) && read,
        "the server and the connection's Read are not held to keep: {}",
        access_state(&harness.app)
    );
    harness.app.apply(Action::KeepAgentChanges(held));
    let kept = harness.run_until(WAIT, |app| {
        app.agents_held.is_empty() && app.approvals.asking.is_empty() && app.agents_on()
    });
    assert!(
        kept,
        "what was kept is not written and served: {}",
        access_state(&harness.app)
    );
}

/// A keyring whose reads wait until it is opened: an approvals read as
/// slow as the test wants.
struct Gated {
    store: crate::secrets::MemoryStore,
    open: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

impl Gated {
    fn wait(&self) {
        let (open, opened) = &*self.open;
        let mut is = open.lock().unwrap();
        while !*is {
            is = opened.wait(is).unwrap();
        }
    }
}

impl crate::secrets::SecretStore for Gated {
    fn read(&mut self, account: &str) -> Result<Option<String>, crate::secrets::SecretError> {
        self.wait();
        self.store.read(account)
    }

    fn write(&mut self, account: &str, secret: &str) -> Result<(), crate::secrets::SecretError> {
        self.store.write(account, secret)
    }

    fn delete(&mut self, account: &str) -> Result<(), crate::secrets::SecretError> {
        self.store.delete(account)
    }
}

/// Approvals read late, as a slow keyring reads them: until they are,
/// nothing is held, so a Keep then keeps nothing and the server, held when
/// they come, would stay held. [`serve`] waits for them first, and keeps
/// what they hold.
#[test]
fn the_server_is_kept_only_once_the_approvals_are_read() {
    let open = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let keyring = Keyring::start(Gated {
        store: crate::secrets::MemoryStore::default(),
        open: open.clone(),
    });
    let backend = Backend::start_with(Waker::default(), keyring);
    let mut harness = Harness::with_backend(egui::vec2(1280.0, 800.0), backend);
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("shop.db");
    tabletist_db::fixtures::write_sqlite_bookshop(&database).unwrap();
    let id = ConnectionId("shop".into());
    harness.app.connections.upsert(SavedConnection {
        id: id.clone(),
        name: "Bookshop".into(),
        group: None,
        environment: crate::env::Environment::Dev,
        read_only: Some(false),
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        onepassword: None,
        spec: tabletist_db::ConnectSpec::sqlite(&database),
        agents: Agents {
            access: AgentAccess::Read,
            ..Agents::default()
        },
    });
    harness.app.settings.mcp_enabled = true;
    // What Live::open did: nothing is held yet, so nothing is kept.
    harness.app.check_agents();
    harness.app.serve_agents();
    harness.settle();
    assert!(!harness.app.approvals.loaded);
    assert!(harness.app.held_shown().is_empty());
    assert!(!harness.app.agents_on());
    {
        let (is, opened) = &*open;
        *is.lock().unwrap() = true;
        opened.notify_all();
    }
    serve(&mut harness, &id);
    assert!(harness.app.agents_on());
    assert!(harness.app.agents_held.is_empty());
}

fn grant(table: &str, operations: &[Operation], expiry_secs: u32) -> Proposals {
    Proposals {
        tables: vec![AllowedTable {
            table: table.parse().unwrap(),
            operations: operations.to_vec(),
        }],
        limits: Limits {
            expiry_secs,
            ..Limits::default()
        },
    }
}

impl Live {
    fn start(operations: &[Operation], expiry_secs: u32) -> Self {
        let dir = tempfile::tempdir().unwrap();
        tabletist_db::fixtures::write_sqlite_bookshop(&dir.path().join("shop.db")).unwrap();
        Self::start_on(dir, operations, expiry_secs)
    }

    /// As [`Live::start`], a new app over the file in `dir` as it is.
    fn start_on(dir: tempfile::TempDir, operations: &[Operation], expiry_secs: u32) -> Self {
        let database = dir.path().join("shop.db");
        let spec = tabletist_db::ConnectSpec::sqlite(&database);
        let mut live = Self::open(dir, spec, None, "main.orders", operations, expiry_secs);
        live.database = database;
        live
    }

    /// The app over `spec`, its password in the keyring, with programs
    /// let to propose `operations` on `table` ("schema.table").
    fn open(
        dir: tempfile::TempDir,
        spec: tabletist_db::ConnectSpec,
        password: Option<String>,
        table: &str,
        operations: &[Operation],
        expiry_secs: u32,
    ) -> Self {
        let program = program();
        let keyring = Keyring::memory();
        let id = ConnectionId("shop".into());
        if let Some(password) = password {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(
                    keyring
                        .write(
                            &crate::secrets::password_account(&id),
                            crate::secrets::SecretString(password),
                        )
                        .wait(),
                )
                .unwrap();
        }
        let saved_password = match spec.driver {
            tabletist_db::Driver::Sqlite => PasswordMode::None,
            tabletist_db::Driver::Postgres | tabletist_db::Driver::MySql => PasswordMode::Keyring,
            tabletist_db::Driver::BigQuery
            | tabletist_db::Driver::Redis
            | tabletist_db::Driver::Files
            | tabletist_db::Driver::ClickHouse => {
                unreachable!("proposals are only on PostgreSQL, MySQL and SQLite")
            }
        };
        let backend = Backend::start_with(Waker::default(), keyring);
        let mut harness = Harness::with_backend(egui::vec2(1280.0, 800.0), backend);
        harness.set_look(crate::theme::Look::macos());
        let (schema, name) = table.split_once('.').unwrap();
        let (schema, name) = (schema.to_owned(), name.to_owned());
        let mut saved = SavedConnection {
            id: id.clone(),
            name: "Bookshop".into(),
            group: None,
            environment: crate::env::Environment::Dev,
            read_only: Some(false),
            password: saved_password,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec,
            agents: Agents {
                access: AgentAccess::Read,
                ..Agents::default()
            },
        };
        harness.app.connections.upsert(saved.clone());
        harness.app.settings.mcp_enabled = true;
        serve(&mut harness, &id);
        let mut live = Self {
            program,
            harness,
            tab: ConnTabId(0),
            id,
            database: PathBuf::new(),
            schema,
            table: name,
            _dir: dir,
        };
        // Before any grant: Read alone proposes nothing.
        live.until_served(0);
        let refused = live.propose_json(&live.phone_of(12, "+1 555 0112"));
        assert_eq!(refused.0, Some(5), "{}", refused.2);
        assert_eq!(error_code(&refused.2), "proposals_off");
        // The files ask; the person confirms it in the app.
        saved.agents.proposals = Some(grant(table, operations, expiry_secs));
        live.harness.app.connections.upsert(saved);
        live.harness.app.check_agents();
        live.harness.settle();
        live.harness.app.apply(Action::ReviewAccess);
        live.harness.click("Review…");
        live.harness.settle();
        live.harness.click("Let programs propose");
        live.harness.settle();
        live.until_served(1);
        // A workspace, whose Agents tab holds the inbox.
        let tab = live.harness.app.active_tab_id();
        live.harness.app.apply(Action::Connect {
            tab,
            conn: live.id.clone(),
        });
        let connected = live.harness.run_until(WAIT, |app| {
            app.workspace(tab).is_some_and(|workspace| {
                matches!(workspace.status, crate::model::SessionStatus::Connected)
                    && !workspace.waits()
            })
        });
        assert!(connected, "the Bookshop opens");
        live.tab = tab;
        live
    }

    fn endpoint(&self) -> PathBuf {
        self.harness.app.dirs.agents_dir()
    }

    fn command(&self, arguments: &[&str]) -> Process {
        let mut command = Process::new(&self.program);
        command
            .args(arguments)
            .arg("--endpoint")
            .arg(self.endpoint())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Runs `tabletist` with `input` on its standard input, the app kept
    /// drawing meanwhile: (exit code, stdout, stderr).
    fn run(&mut self, arguments: &[&str], input: &str) -> (Option<i32>, String, String) {
        let mut child = self.command(arguments).spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let waiting = std::thread::spawn(move || child.wait_with_output().unwrap());
        let deadline = Instant::now() + WAIT;
        while !waiting.is_finished() {
            assert!(Instant::now() < deadline, "tabletist did not end");
            self.harness.frame(Vec::new());
            std::thread::sleep(Duration::from_millis(10));
        }
        let Output {
            status,
            stdout,
            stderr,
        } = waiting.join().unwrap();
        (
            status.code(),
            String::from_utf8(stdout).unwrap(),
            String::from_utf8(stderr).unwrap(),
        )
    }

    fn propose_json(&mut self, proposal: &Value) -> (Option<i32>, String, String) {
        self.run(
            &[
                "propose",
                "Bookshop · dev",
                "--json-stdin",
                "--format",
                "json",
            ],
            &proposal.to_string(),
        )
    }

    fn propose_sql(
        &mut self,
        statement: &str,
        params: &Value,
        reason: &str,
    ) -> (Option<i32>, String, String) {
        let params = params.to_string();
        self.run(
            &[
                "propose",
                "Bookshop · dev",
                "--stdin",
                "--params",
                &params,
                "--reason",
                reason,
                "--format",
                "json",
            ],
            statement,
        )
    }

    /// What `tabletist proposal` says of `id` now.
    fn status(&mut self, id: &str) -> Value {
        let (code, stdout, stderr) = self.run(&["proposal", id, "--format", "json"], "");
        assert_eq!(code, Some(0), "{stderr}");
        serde_json::from_str(&stdout).unwrap()
    }

    /// `tabletist proposal` is told it knows no such proposal.
    fn unknown(&mut self, id: &ProposalId) {
        let (code, _, stderr) = self.run(&["proposal", id.as_str(), "--format", "json"], "");
        assert_eq!(code, Some(4), "{stderr}");
        assert_eq!(error_code(&stderr), "unknown_proposal");
    }

    /// Until `tabletist doctor` says programs may propose on `count`
    /// connections.
    fn until_served(&mut self, count: u64) {
        let deadline = Instant::now() + WAIT;
        loop {
            let (_, stdout, _) = self.run(&["doctor", "--format", "json"], "");
            let report: Value = serde_json::from_str(&stdout).unwrap_or_default();
            if report["status"] == "ready" && report["app"]["proposals"] == count {
                return;
            }
            assert!(Instant::now() < deadline, "doctor: {report}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A proposal submitted: its id, pending.
    fn submitted(&mut self, said: (Option<i32>, String, String)) -> ProposalId {
        let (code, stdout, stderr) = said;
        assert_eq!(code, Some(0), "{stderr}");
        let told: Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(told["status"], "pending", "{told}");
        let id = told["proposal"].as_str().unwrap();
        let id = ProposalId::parse(id).unwrap();
        // The desktop is told of it.
        let shown = self.harness.run_until(WAIT, |app| {
            app.agents
                .proposals
                .iter()
                .any(|card| card.id == id && card.status == Status::Pending)
        });
        assert!(shown, "the inbox shows it");
        id
    }

    /// Opens `id`'s review in the workspace, as its row in the inbox does.
    fn review(&mut self, id: &ProposalId) {
        self.harness.app.apply(Action::OpenProposal {
            tab: self.tab,
            id: Some(id.clone()),
        });
        let reviewed = self
            .harness
            .run_until(WAIT, |app| app.agents.reviews.contains_key(id));
        assert!(reviewed, "the review arrives");
        self.harness.settle();
    }

    /// Ticks the box and clicks Approve once it arms, as the person does.
    fn approve(&mut self, rows: usize) {
        let checked = match rows {
            1 => "I have checked the 1 row above".to_owned(),
            rows => format!("I have checked the {rows} rows above"),
        };
        let ticked = Instant::now();
        crate::proposals::review::at_time(ticked, || {
            self.harness.click_as(&checked, Role::CheckBox);
        });
        // Both the button and the action must see the full arming interval.
        crate::proposals::review::at_time(ticked + crate::model::APPROVE_ARMS_AFTER, || {
            let tree = self.harness.settle();
            let at = bounds(&tree, "Approve and save", Role::Button)
                .unwrap_or_else(|| panic!("no armed Approve: {:?}", labels(&tree)))
                .center();
            click_at(&mut self.harness, at);
        });
    }

    /// Each of `parts` is in what the app shows now.
    fn shows(&mut self, parts: &[&str]) {
        let tree = self.harness.settle();
        let said = labels(&tree).join("\n");
        for part in parts {
            assert!(said.contains(part), "{part:?} in {said}");
        }
    }

    fn reject(&mut self) {
        self.harness.click_as("Reject", Role::Button);
    }

    /// Until the desktop's card of `id` says `status`.
    fn until(&mut self, id: &ProposalId, status: Status) {
        let reached = self.harness.run_until(WAIT, |app| {
            app.agents
                .proposals
                .iter()
                .any(|card| card.id == *id && card.status == status)
        });
        assert!(reached, "{status:?}");
    }

    fn file(&self) -> Vec<Option<Vec<u8>>> {
        ["", "-journal", "-wal"]
            .iter()
            .map(|suffix| {
                let mut path = self.database.clone().into_os_string();
                path.push(suffix);
                std::fs::read(path).ok()
            })
            .collect()
    }

    /// What the app keeps on disk of programs' calls and of the SQL run:
    /// the log of calls and the history, with their journals, as text.
    fn kept(&self) -> String {
        let dirs = &self.harness.app.dirs;
        let mut kept = Vec::new();
        for file in [dirs.agents_log_file(), dirs.history_file()] {
            for suffix in ["", "-wal", "-journal"] {
                let mut name = file.clone().into_os_string();
                name.push(suffix);
                kept.extend(std::fs::read(name).unwrap_or_default());
            }
        }
        String::from_utf8_lossy(&kept).into_owned()
    }

    fn phones(&self) -> Vec<(i64, Option<String>)> {
        let connection = rusqlite::Connection::open(&self.database).unwrap();
        let mut statement = connection
            .prepare("SELECT id, phone FROM orders ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }
}

fn click_at(harness: &mut Harness, at: egui::Pos2) {
    harness.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        harness.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    harness.settle();
}

fn error_code(stderr: &str) -> String {
    let told: Value =
        serde_json::from_str(stderr.lines().last().unwrap_or_default()).unwrap_or_default();
    told["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

impl Live {
    /// A structured proposal of `order`'s phone.
    fn phone_of(&self, order: i64, phone: &str) -> Value {
        serde_json::json!({
            "reason": "The customer gave a new number",
            "changes": [{
                "op": "update",
                "schema": self.schema,
                "table": self.table,
                "key": {"id": order},
                "set": {"phone": phone}
            }]
        })
    }
}

const MULTIROW: &str = "UPDATE orders SET phone = ? WHERE id IN (?, ?) OR (id >= ? AND id <= ?)";

/// Both forms, each approved in the app: written once, as reviewed, and
/// read back by a later `tabletist proposal` as committed; nothing
/// written before.
#[test]
fn both_forms_are_written_once_after_the_persons_approval_and_never_before() {
    let mut live = Live::start(&[Operation::Update], 900);
    let before = live.phones();
    let file = live.file();
    // Structured.
    let id = submit(&mut live, 12, "+1 555 0112");
    assert_eq!(live.file(), file, "nothing written by the submission");
    let told = live.status(id.as_str());
    assert_eq!(told["status"], "pending");
    live.review(&id);
    live.shows(&[
        "Update 1 row in main.orders",
        "Bookshop · dev",
        "The customer gave a new number",
        "'+1 555 0112'",
    ]);
    assert_eq!(live.file(), file, "nothing written by the review");
    live.approve(1);
    live.until(&id, Status::Committed);
    let told = live.status(id.as_str());
    assert_eq!(told["status"], "committed", "{told}");
    assert_eq!(told["outcome"]["rows_written"], 1, "{told}");
    let after = live.phones();
    for (was, is) in before.iter().zip(&after) {
        match was.0 {
            12 => assert_eq!(is.1.as_deref(), Some("+1 555 0112")),
            _ => assert_eq!(was, is),
        }
    }
    // Approved again, as a second click sent before the first was
    // answered would: written once only, and still committed.
    let written = live.file();
    let digest = live
        .harness
        .app
        .agents
        .proposals
        .iter()
        .find(|card| card.id == id)
        .unwrap()
        .digest
        .clone();
    live.harness
        .app
        .backend
        .send(crate::backend::Command::Agents(
            crate::backend::AgentsCommand::ApproveProposal {
                id: id.clone(),
                digest,
            },
        ));
    std::thread::sleep(Duration::from_millis(300));
    live.harness.settle();
    assert_eq!(live.file(), written);
    assert_eq!(live.status(id.as_str())["status"], "committed");
    live.harness.app.apply(Action::OpenProposal {
        tab: live.tab,
        id: Some(id.clone()),
    });
    live.harness.settle();
    assert!(!live.harness.has("Approve and save"));
    // A statement over several rows, its values typed.
    let before = live.phones();
    let said = live.propose_sql(
        MULTIROW,
        &serde_json::json!(["+1 555 0100", 1, 2, 10, 11]),
        "Numbers moved to the new exchange",
    );
    let id = live.submitted(said);
    assert_eq!(live.file(), written, "nothing written by the submission");
    live.review(&id);
    // The statement as sent, and what will run.
    live.shows(&[
        "Update 4 rows in main.orders",
        "Numbers moved to the new exchange",
        MULTIROW,
        "? #1 = '+1 555 0100'",
    ]);
    live.approve(4);
    live.until(&id, Status::Committed);
    let told = live.status(id.as_str());
    assert_eq!(told["status"], "committed", "{told}");
    assert_eq!(told["outcome"]["rows_written"], 4, "{told}");
    for (was, is) in before.iter().zip(live.phones()) {
        match was.0 {
            1 | 2 | 10 | 11 => assert_eq!(is.1.as_deref(), Some("+1 555 0100")),
            _ => assert_eq!(*was, is),
        }
    }
    // The log of calls and the SQL history hold neither form's values,
    // words, statement or names: the review showed them, nothing kept
    // them.
    std::thread::sleep(Duration::from_millis(500));
    live.harness.settle();
    let kept = live.kept();
    assert!(
        kept.contains("proposal"),
        "the log has the proposals' events"
    );
    assert!(
        kept.contains("Approved a proposed change (4 rows)"),
        "the history has the approvals"
    );
    for never in [
        "+1 555 0112",
        "+1 555 0100",
        "The customer gave a new number",
        "Numbers moved to the new exchange",
        "UPDATE",
        "phone",
        "45 55 50 01 05",
    ] {
        assert!(!kept.contains(never), "{never} is kept");
    }
}

/// A structured proposal of `order`'s phone, submitted.
fn submit(live: &mut Live, order: i64, phone: &str) -> ProposalId {
    let said = live.propose_json(&live.phone_of(order, phone));
    live.submitted(said)
}

/// Rejected, changed under it, its connection edited, its grant taken
/// back, or the access server restarted: nothing written, each told as it
/// ended, never as saved.
#[test]
fn what_is_not_approved_writes_nothing_and_says_how_it_ended() {
    let mut live = Live::start(&[Operation::Update], 900);
    let file = live.file();
    // Rejected.
    let id = submit(&mut live, 12, "+1 555 0112");
    live.review(&id);
    live.reject();
    live.until(&id, Status::Rejected);
    assert_eq!(live.status(id.as_str())["status"], "rejected");
    assert_eq!(live.file(), file);
    // Stale: the row changed after the preview; approving writes nothing.
    let id = submit(&mut live, 11, "+1 555 0111");
    live.review(&id);
    rusqlite::Connection::open(&live.database)
        .unwrap()
        .execute_batch("UPDATE orders SET phone = 'changed by hand' WHERE id = 11")
        .unwrap();
    let file = live.file();
    live.approve(1);
    live.until(&id, Status::Stale);
    let told = live.status(id.as_str());
    assert_eq!(told["status"], "stale", "{told}");
    assert_eq!(live.file(), file);
    assert_eq!(
        live.phones()
            .iter()
            .find(|(id, _)| *id == 11)
            .unwrap()
            .1
            .as_deref(),
        Some("changed by hand")
    );
    // The grant taken back in the connection's editor.
    let id = submit(&mut live, 12, "+1 555 0112");
    let look = crate::theme::Look::macos();
    live.harness.app.apply(Action::EditAgents {
        conn: live.id.clone(),
        allow: false,
    });
    live.harness.settle();
    live.harness
        .click(&look.label("Let programs propose changes to these tables"));
    live.harness.settle();
    live.harness
        .app
        .apply(Action::SaveConnection { connect: false });
    live.harness.settle();
    live.until(&id, Status::Revoked);
    assert_eq!(live.status(id.as_str())["status"], "revoked");
    assert_eq!(live.file(), file);
    live.until_served(0);
}

/// A connection edited to read-only while a proposal waits: revoked, and
/// nothing written.
#[test]
fn a_connection_edited_while_a_proposal_waits_revokes_it() {
    let mut live = Live::start(&[Operation::Update], 900);
    let file = live.file();
    let id = submit(&mut live, 12, "+1 555 0112");
    let mut saved = live.harness.app.connections.get(&live.id).unwrap().clone();
    saved.read_only = Some(true);
    live.harness.app.connections.upsert(saved);
    live.harness.app.check_agents();
    live.harness.app.send_agents_policy();
    live.until(&id, Status::Revoked);
    // The program is told nothing of it under what the connection is now.
    live.unknown(&id);
    assert_eq!(live.file(), file);
    live.until_served(0);
}

/// Programmatic access turned off: what was pending is revoked. The app
/// started anew over the same file knows no proposal of before. Neither
/// writes anything.
#[test]
fn access_turned_off_revokes_and_a_restart_forgets_and_neither_writes() {
    let mut live = Live::start(&[Operation::Update], 900);
    let file = live.file();
    let id = submit(&mut live, 12, "+1 555 0112");
    let switch = |live: &mut Live, on| {
        live.harness
            .app
            .apply(Action::SetOption(crate::settings::OptionValue::AgentsOn(
                on,
            )));
        live.harness.settle();
    };
    switch(&mut live, false);
    let (code, _, _) = live.run(&["doctor", "--format", "json"], "");
    assert_eq!(code, Some(3), "access is off");
    live.until(&id, Status::Revoked);
    switch(&mut live, true);
    live.until_served(1);
    assert_eq!(live.status(id.as_str())["status"], "revoked");
    assert_eq!(live.file(), file);
    // Pending when the app ends, and asked of the next one.
    let id = submit(&mut live, 12, "+1 555 0112");
    let Live { harness, _dir, .. } = live;
    drop(harness);
    let mut live = Live::start_on(_dir, &[Operation::Update], 900);
    let (code, _, stderr) = live.run(&["proposal", id.as_str(), "--format", "json"], "");
    assert_eq!(code, Some(4), "{stderr}");
    assert_eq!(error_code(&stderr), "unknown_proposal");
    assert!(live.harness.app.agents.proposals.is_empty());
    assert_eq!(live.file(), file);
}

/// Left past its time: expired, as the next `tabletist proposal` says,
/// and never written. The shortest expiry a grant takes is a minute.
#[test]
fn a_proposal_left_past_its_time_expires_and_writes_nothing() {
    let mut live = Live::start(&[Operation::Update], 60);
    let file = live.file();
    let id = submit(&mut live, 12, "+1 555 0112");
    // Advance only this actor's expiry clock. The periodic task must still
    // expire the proposal and tell the desktop before the CLI asks about it.
    live.harness
        .app
        .backend
        .send(crate::backend::Command::Agents(
            crate::backend::AgentsCommand::PinProposalExpiry(
                Instant::now() + Duration::from_secs(60),
            ),
        ));
    live.until(&id, Status::Expired);
    assert_eq!(live.status(id.as_str())["status"], "expired");
    assert_eq!(live.file(), file);
}

/// A submission stopped while its preview waits for the file: nothing is
/// held, nothing shown, and nothing written.
#[test]
fn a_submission_stopped_while_it_waits_holds_nothing() {
    let mut live = Live::start(&[Operation::Update], 900);
    let file = live.file();
    let holder = rusqlite::Connection::open(&live.database).unwrap();
    holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let mut child = live
        .command(&[
            "propose",
            "Bookshop · dev",
            "--json-stdin",
            "--format",
            "json",
        ])
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(live.phone_of(12, "+1 555 0112").to_string().as_bytes())
        .unwrap();
    // It reaches the app, and waits for the file.
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(800) {
        live.harness.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        child.try_wait().unwrap().is_none(),
        "still waiting for the file when stopped"
    );
    child.kill().unwrap();
    let _ = child.wait();
    holder.execute_batch("ROLLBACK").unwrap();
    drop(holder);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        live.harness.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(live.harness.app.agents.proposals.is_empty());
    assert_eq!(live.file(), file);
    // Nothing of it is left in the way of the next one.
    let id = submit(&mut live, 12, "+1 555 0112");
    assert_eq!(live.harness.app.agents.proposals.len(), 1);
    assert_eq!(live.status(id.as_str())["status"], "pending");
    assert_eq!(live.file(), file);
}

/// A server of the tests' own, as its URL names it.
struct Server {
    url: String,
    postgres: bool,
}

/// The servers set for this run.
fn servers() -> Vec<Server> {
    let set = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|url| !url.trim().is_empty())
    };
    let mut found = Vec::new();
    if let Some(url) = set("TABLETIST_TEST_PG_URL") {
        found.push(Server {
            url,
            postgres: true,
        });
    }
    if let Some(url) = set("TABLETIST_TEST_MYSQL_URL") {
        found.push(Server {
            url,
            postgres: false,
        });
    }
    if found.is_empty() {
        eprintln!("skipped: no server URL is set");
    }
    found
}

impl Server {
    fn spec(&self) -> (tabletist_db::ConnectSpec, tabletist_db::Secrets) {
        let (mut spec, secrets) = tabletist_db::ConnectSpec::from_url(&self.url).unwrap();
        spec.tls = tabletist_db::TlsMode::Disable;
        (spec, secrets)
    }

    /// The schema of the table: its own on PostgreSQL, the URL's database
    /// on MySQL and MariaDB.
    fn schema(&self) -> String {
        match self.postgres {
            true => "proposals_e2e".to_owned(),
            false => self.spec().0.database.clone(),
        }
    }

    fn dialect(&self) -> tabletist_db::Dialect {
        match self.postgres {
            true => tabletist_db::Dialect::Postgres,
            false => tabletist_db::Dialect::MySql,
        }
    }

    /// Runs `script` as the tests' own user, in a session of its own:
    /// what each statement read.
    fn run(&self, script: &str) -> Vec<Vec<Vec<tabletist_db::Value>>> {
        let (spec, secrets) = self.spec();
        let statements = tabletist_db::sql::statements(self.dialect(), script);
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let admin = tabletist_db::Connection::connect_with(
                    &spec,
                    &secrets,
                    &tabletist_db::HostKeys::default(),
                    tabletist_db::Access::Writable,
                )
                .await
                .unwrap();
                let outcome = admin
                    .run_script(
                        &statements,
                        100,
                        tabletist_db::ScriptMode::Write,
                        &tabletist_db::StopFlag::new(),
                    )
                    .await
                    .unwrap();
                let _ = admin.close().await;
                outcome
            })
            .results
            .into_iter()
            .filter_map(|result| match result.outcome {
                tabletist_db::StatementOutcome::Rows { rows, .. } => Some(rows),
                _ => None,
            })
            .collect()
    }

    /// The table made again, rows 1 to 12, and none of what proposals do
    /// not take.
    fn table(&self) {
        let schema = self.schema();
        let script = match self.postgres {
            true => format!(
                "CREATE SCHEMA IF NOT EXISTS {schema};
                 DROP TABLE IF EXISTS {schema}.orders_e2e;
                 CREATE TABLE {schema}.orders_e2e (id integer PRIMARY KEY, phone text);"
            ),
            false => "DROP TABLE IF EXISTS orders_e2e;
                 CREATE TABLE orders_e2e (id INT PRIMARY KEY, phone TEXT) ENGINE = InnoDB;"
                .to_owned(),
        };
        self.run(&script);
        let rows: Vec<String> = (1..=12)
            .map(|id| format!("({id}, '+1 555 01{id:02}')"))
            .collect();
        self.run(&format!(
            "INSERT INTO {schema}.orders_e2e (id, phone) VALUES {}",
            rows.join(", ")
        ));
    }

    /// Every row, and on PostgreSQL the transaction that wrote it last: a
    /// write of any kind changes it.
    fn rows(&self) -> Vec<Vec<tabletist_db::Value>> {
        let schema = self.schema();
        let select = match self.postgres {
            true => format!("SELECT xmin::text, id, phone FROM {schema}.orders_e2e ORDER BY id"),
            false => format!("SELECT id, phone FROM {schema}.orders_e2e ORDER BY id"),
        };
        self.run(&select).remove(0)
    }

    /// What keeps the tests' own user from seeing a table whole, in
    /// words, where anything does. Every proposal on MySQL and MariaDB
    /// needs `PROCESS`, and `TRIGGER` held directly on the table, its
    /// database or everything; on a MySQL server with partial revokes on,
    /// a global one does not count. Asked of the server's grants here, not
    /// of the app. PostgreSQL needs neither.
    fn unseen(&self) -> Option<&'static str> {
        if self.postgres {
            return None;
        }
        // As the preview's pin asks it: the account split at its last
        // `@`, and every name compared byte for byte.
        let grantee = "CAST(CONCAT('''', \
             SUBSTRING(CURRENT_USER(), 1, CHAR_LENGTH(CURRENT_USER()) \
               - CHAR_LENGTH(SUBSTRING_INDEX(CURRENT_USER(), '@', -1)) - 1), \
             '''@''', SUBSTRING_INDEX(CURRENT_USER(), '@', -1), '''') AS BINARY)";
        let schema = self.schema();
        // A global grant counts only where MySQL's partial revokes cannot
        // take it from one database; MariaDB has none.
        let mariadb = self.run("SELECT VERSION()");
        let partial = match mariadb
            .first()
            .and_then(|rows| rows.first())
            .and_then(|row| row.first())
        {
            Some(tabletist_db::Value::Text(version)) if version.contains("MariaDB") => "0",
            _ => "@@global.partial_revokes",
        };
        let read = self.run(&format!(
            "SELECT CAST(COUNT(*) AS CHAR) FROM information_schema.USER_PRIVILEGES \
               WHERE CAST(GRANTEE AS BINARY) = {grantee} AND PRIVILEGE_TYPE = 'PROCESS';
             SELECT CAST(COUNT(*) AS CHAR) FROM ( \
               SELECT 1 AS held FROM information_schema.USER_PRIVILEGES \
                 WHERE CAST(GRANTEE AS BINARY) = {grantee} AND PRIVILEGE_TYPE = 'TRIGGER' AND {partial} = 0 \
               UNION ALL SELECT 1 FROM information_schema.SCHEMA_PRIVILEGES \
                 WHERE CAST(GRANTEE AS BINARY) = {grantee} AND PRIVILEGE_TYPE = 'TRIGGER' \
                   AND CAST(TABLE_SCHEMA AS BINARY) = CAST('{schema}' AS BINARY) \
               UNION ALL SELECT 1 FROM information_schema.TABLE_PRIVILEGES \
                 WHERE CAST(GRANTEE AS BINARY) = {grantee} AND PRIVILEGE_TYPE = 'TRIGGER' \
                   AND CAST(TABLE_SCHEMA AS BINARY) = CAST('{schema}' AS BINARY) \
                   AND CAST(TABLE_NAME AS BINARY) = CAST('orders_e2e' AS BINARY)) AS g;
             SELECT CAST({partial} AS CHAR);"
        ));
        assert_eq!(read.len(), 3, "both grants and partial revokes read");
        let said = |at: usize, value: &str| {
            matches!(
                read[at].first().and_then(|row| row.first()),
                Some(tabletist_db::Value::Text(text)) if &**text == value
            )
        };
        match (said(0, "0"), said(1, "0"), said(2, "1")) {
            (true, _, _) => Some("holds no PROCESS"),
            (false, true, true) => Some(
                "holds TRIGGER only globally, which a server with partial revokes on does not \
                 count: only TRIGGER on the table or its database does",
            ),
            (false, true, false) => Some("holds no direct TRIGGER"),
            (false, false, _) => None,
        }
    }

    fn drop_table(&self) {
        self.run(&format!(
            "DROP TABLE IF EXISTS {}.orders_e2e",
            self.schema()
        ));
    }
}

/// A row's key: the column before its phone.
fn key(row: &[tabletist_db::Value]) -> i64 {
    match row.len().checked_sub(2).map(|at| &row[at]) {
        Some(tabletist_db::Value::Int(id)) => *id,
        other => panic!("not a row of orders_e2e: {other:?}"),
    }
}

fn ids(rows: &[Vec<tabletist_db::Value>]) -> Vec<i64> {
    rows.iter().map(|row| key(row)).collect()
}

/// On each server set: a statement over several rows approved and
/// written once; a structured change rejected; one whose row changed
/// behind it stale. Nothing written but what was approved.
#[test]
fn each_server_writes_once_what_the_person_approved_and_nothing_else() {
    for server in servers() {
        let engine = match server.postgres {
            true => "PostgreSQL",
            false => "MySQL or MariaDB",
        };
        server.table();
        let (spec, secrets) = server.spec();
        let schema = server.schema();
        let mut live = Live::open(
            tempfile::tempdir().unwrap(),
            spec,
            secrets.password,
            &format!("{schema}.orders_e2e"),
            &[Operation::Update],
            900,
        );
        let before = server.rows();
        assert_eq!(ids(&before), (1..=12).collect::<Vec<_>>(), "{engine}");
        let statement = match server.postgres {
            true => format!(
                "UPDATE {schema}.orders_e2e SET phone = $1 WHERE id IN ($2, $3) OR (id >= $4 AND id <= $5)"
            ),
            false => "UPDATE orders_e2e SET phone = ? WHERE id IN (?, ?) OR (id >= ? AND id <= ?)"
                .to_owned(),
        };
        let said = live.propose_sql(
            &statement,
            &serde_json::json!(["+1 555 0100", 1, 2, 10, 11]),
            "Numbers moved to the new exchange",
        );
        if let Some(unseen) = server.unseen() {
            // Without PROCESS or a TRIGGER that counts the table is not
            // seen whole: each form is refused for that, and writes nothing.
            let json = live.phone_of(12, "+1 555 0112");
            let json = live.propose_json(&json);
            for (code, stdout, stderr) in [said, json] {
                assert_eq!(code, Some(5), "{engine}: {stderr}");
                assert_eq!(
                    error_code(&stderr),
                    tabletist_access::code::METADATA_NOT_VISIBLE,
                    "{engine}: {stderr}"
                );
                assert!(!stdout.contains("prop_"), "{engine}: {stdout}");
            }
            live.harness.settle();
            assert!(
                live.harness.app.agents.proposals.is_empty(),
                "{engine}: nothing waits"
            );
            assert_eq!(server.rows(), before, "{engine}: nothing written");
            eprintln!(
                "skipped: approving on {engine}: the tests' user {unseen}, and every proposal \
                 there needs both; each form was refused metadata_not_visible and wrote nothing"
            );
            drop(live);
            server.drop_table();
            continue;
        }
        let id = live.submitted(said);
        assert_eq!(server.rows(), before, "{engine}: nothing written before");
        live.review(&id);
        live.shows(&[&statement, "Numbers moved to the new exchange"]);
        assert_eq!(
            server.rows(),
            before,
            "{engine}: nothing written by the review"
        );
        live.approve(4);
        live.until(&id, Status::Committed);
        let told = live.status(id.as_str());
        assert_eq!(told["status"], "committed", "{engine}: {told}");
        assert_eq!(told["outcome"]["rows_written"], 4, "{engine}: {told}");
        let after = server.rows();
        assert_eq!(ids(&after), ids(&before), "{engine}: every row is there");
        let mut changed = 0;
        for (was, is) in before.iter().zip(&after) {
            match [1, 2, 10, 11].contains(&key(was)) {
                true => {
                    assert_eq!(
                        is.last(),
                        Some(&tabletist_db::Value::Text("+1 555 0100".into())),
                        "{engine}: {is:?}"
                    );
                    changed += 1;
                }
                false => assert_eq!(was, is, "{engine}"),
            }
        }
        assert_eq!(changed, 4, "{engine}");
        // Rejected: nothing written.
        let id = submit(&mut live, 12, "+1 555 0112");
        live.review(&id);
        live.reject();
        live.until(&id, Status::Rejected);
        assert_eq!(live.status(id.as_str())["status"], "rejected");
        assert_eq!(server.rows(), after, "{engine}");
        // Changed behind it: stale, and only that change is there.
        let id = submit(&mut live, 3, "+1 555 0003");
        live.review(&id);
        server.run(&format!(
            "UPDATE {schema}.orders_e2e SET phone = 'changed by hand' WHERE id = 3"
        ));
        let behind = server.rows();
        live.approve(1);
        live.until(&id, Status::Stale);
        assert_eq!(live.status(id.as_str())["status"], "stale");
        assert_eq!(server.rows(), behind, "{engine}");
        drop(live);
        server.drop_table();
    }
}

/// The proposals the program's help, the skill and the website show, as
/// written: each is taken on the Bookshop, waits with rows to change, and
/// writes nothing until approved.
#[test]
fn the_proposals_the_help_the_skill_and_the_website_show_are_taken_as_written() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |at: &str| std::fs::read_to_string(root.join(at)).unwrap();
    let parsed = |text: &str| serde_json::from_str::<Value>(text.trim()).ok();
    let mut shown: Vec<(&str, Value)> = Vec::new();
    let help = crate::entrypoint::help::PROPOSE_EXAMPLES;
    for block in help.split("\n\n  {").skip(1) {
        let text = format!("{{{}", block.split("\n\n").next().unwrap());
        shown.push(("help", parsed(&text).unwrap()));
    }
    let skill = read("skills/tabletist/SKILL.md");
    // Each here-document after a `tabletist propose` line; `run`'s are
    // values, not proposals.
    let commands = skill
        .split("<<'JSON'\n")
        .map(|before| before.lines().last());
    for (block, command) in skill.split("<<'JSON'\n").skip(1).zip(commands) {
        if command.is_some_and(|command| command.contains("tabletist propose")) {
            let text = block.split("JSON").next().unwrap();
            shown.push(("skill", parsed(text).unwrap()));
        }
    }
    let site = read("docs/src/content/docs/command-line.md");
    for block in site.split("```json\n").skip(1) {
        if let Some(proposal) = parsed(block.split("```").next().unwrap())
            && proposal.get("reason").is_some()
        {
            shown.push(("website", proposal));
        }
    }
    let count = |from: &str| shown.iter().filter(|(at, _)| *at == from).count();
    assert_eq!((count("help"), count("skill"), count("website")), (2, 2, 2));
    let mut live = Live::start(&[Operation::Update], 900);
    let file = live.file();
    let ask = |live: &mut Live, from: &str, said: (Option<i32>, String, String)| {
        let id = live.submitted(said);
        let rows = live.status(id.as_str())["impact"]["rows"].as_u64();
        assert!(rows.is_some_and(|rows| rows >= 1), "{from}: {rows:?}");
        live.review(&id);
        live.reject();
        live.until(&id, Status::Rejected);
    };
    for (from, proposal) in &shown {
        let said = live.propose_json(proposal);
        ask(&mut live, from, said);
    }
    // The statement alone, as the help and the website send it.
    let line = "--sql-stdin --reason \"Drop early phones\" --params '[5, 12]' < change.sql";
    assert!(help.contains(line) && site.contains(line));
    let statement = shown
        .iter()
        .find_map(|(_, proposal)| proposal["sql"].as_str())
        .unwrap()
        .to_owned();
    let said = live.run(
        &[
            "propose",
            "Bookshop · dev",
            "--sql-stdin",
            "--reason",
            "Drop early phones",
            "--params",
            "[5, 12]",
            "--format",
            "json",
        ],
        &statement,
    );
    ask(&mut live, "the statement alone", said);
    assert_eq!(live.file(), file, "nothing written");
}
