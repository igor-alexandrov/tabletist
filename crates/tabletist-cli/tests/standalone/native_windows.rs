//! Standalone mode on Windows as it is installed: the real root under
//! `ProgramData`, an administrator's, and each command run as an ordinary
//! user of the computer. This runs only on a machine made to be thrown
//! away, which `packaging/ci/standalone-windows.ps1` prepares and marks.
//! Anywhere else each test says it was skipped, or fails with
//! `TABLETIST_STANDALONE_REQUIRED=1`.
//!
//! The tests are an administrator's process and change the files; the user
//! runs [`agent`], a copy of this test program, which runs the commands it
//! finds written down and keeps what each said, byte for byte. Its password
//! is read from the environment by PowerShell and never written or shown.

use std::os::windows::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use serde_json::{Value, json as value};

use crate::PROGRAM;
use crate::jail::{SENTINEL, args, bookshop_profile, duckdb_profile, json, refused, untimed};

#[path = "transcript.rs"]
mod transcript;

/// Written out here and not taken from the program: these are the places
/// an administrator is told of.
const TOP: &str = r"C:\ProgramData\Tabletist";
const ROOT: &str = r"C:\ProgramData\Tabletist\Standalone";
const POLICY: &str = r"C:\ProgramData\Tabletist\Standalone\managed.toml";
const AUDIT: &str = r"C:\ProgramData\Tabletist\Standalone\audit";

/// The script's mark: without it nothing here is changed.
const MARK: &str = ".disposable-ci-runner";

const ADMINISTRATORS: &str = "S-1-5-32-544";
const USERS: &str = "S-1-5-32-545";

/// The user the programs run as, and a folder of the tests' own that user
/// may write.
struct Runner {
    user: String,
    sid: String,
    /// An administrator, whose processes are not elevated when another
    /// starts them.
    administrator: String,
    administrator_sid: String,
    dir: PathBuf,
}

fn runner() -> Result<&'static Runner, &'static str> {
    static RUNNER: OnceLock<Result<Runner, String>> = OnceLock::new();
    RUNNER
        .get_or_init(|| {
            let var = |name: &str| std::env::var(name).map_err(|_| format!("{name} is not set"));
            if var("TABLETIST_STANDALONE_DISPOSABLE")? != "1" || var("GITHUB_ACTIONS")? != "true" {
                return Err("this is not a disposable CI runner".to_owned());
            }
            let marked = Path::new(TOP).join(MARK);
            if !marked.is_file() {
                return Err(format!("{} is not there", marked.display()));
            }
            // For PowerShell alone, and only that it is there.
            var("TABLETIST_NATIVE_PASSWORD").map(drop)?;
            Ok(Runner {
                user: var("TABLETIST_NATIVE_WORKLOAD")?,
                sid: var("TABLETIST_NATIVE_SID")?,
                administrator: var("TABLETIST_NATIVE_ADMINISTRATOR")?,
                administrator_sid: var("TABLETIST_NATIVE_ADMINISTRATOR_SID")?,
                dir: var("TABLETIST_NATIVE_DIR")?.into(),
            })
        })
        .as_ref()
        .map_err(String::as_str)
}

/// Runs `script` in Windows PowerShell with `variables`; it must succeed.
fn powershell(script: &str, variables: &[(&str, &str)]) -> Output {
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!("$ErrorActionPreference = 'Stop'\n{script}"))
        // The other PowerShell's modules are not this one's.
        .env_remove("PSModulePath")
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{script}: {output:?}");
    output
}

fn icacls(at: &str, words: &[&str]) {
    let output = Command::new("icacls").arg(at).args(words).output().unwrap();
    assert!(output.status.success(), "{at} {words:?}: {output:?}");
}

fn grant(at: &str, sid: &str, rights: &str) {
    icacls(at, &["/grant", &format!("*{sid}:{rights}")]);
}

fn revoke(at: &str, sid: &str) {
    icacls(at, &["/remove", &format!("*{sid}")]);
}

fn owned_by(at: &str, sid: &str) {
    icacls(at, &["/setowner", &format!("*{sid}")]);
}

/// Gives the folder `at` its owner and whole access control list at once.
fn secured(at: &str, sddl: &str) {
    powershell(
        "$security = New-Object System.Security.AccessControl.DirectorySecurity\n\
         $security.SetSecurityDescriptorSddlForm($env:SDDL)\n\
         [System.IO.Directory]::SetAccessControl($env:AT, $security)",
        &[("AT", at), ("SDDL", sddl)],
    );
}

/// A command for the user to run.
#[derive(Clone)]
struct Job {
    program: PathBuf,
    arguments: Vec<String>,
    stdin: String,
    variables: Vec<(String, String)>,
}

impl Job {
    fn new(program: impl Into<PathBuf>, arguments: &[&str]) -> Self {
        Self {
            program: program.into(),
            arguments: arguments.iter().map(|&word| word.to_owned()).collect(),
            stdin: String::new(),
            variables: Vec::new(),
        }
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.variables.push((name.to_owned(), value.to_owned()));
        self
    }
}

/// Not a test: what the user runs, a copy of this program beside a
/// `jobs.json`. Every command is started before any is waited for.
#[test]
#[ignore = "run by the other tests, as the ordinary user"]
fn agent() {
    let own = std::env::current_exe().unwrap();
    let dir = own.parent().unwrap();
    let Ok(jobs) = std::fs::read(dir.join("jobs.json")) else {
        return;
    };
    let jobs: Value = serde_json::from_slice(&jobs).unwrap();
    let file = |name: &str, at: usize| dir.join(format!("{name}.{at}"));
    let mut children = Vec::new();
    for (at, job) in jobs.as_array().unwrap().iter().enumerate() {
        std::fs::write(file("in", at), job["stdin"].as_str().unwrap()).unwrap();
        let words = |key: &str| job[key].as_array().unwrap().clone();
        let mut command = Command::new(job["program"].as_str().unwrap());
        command
            .args(words("arguments").iter().map(|word| word.as_str().unwrap()))
            .stdin(std::fs::File::open(file("in", at)).unwrap())
            .stdout(std::fs::File::create(file("out", at)).unwrap())
            .stderr(std::fs::File::create(file("err", at)).unwrap());
        for pair in words("variables") {
            command.env(pair[0].as_str().unwrap(), pair[1].as_str().unwrap());
        }
        children.push(command.spawn().unwrap());
    }
    for (at, mut child) in children.into_iter().enumerate() {
        let code = child.wait().unwrap().code().unwrap();
        std::fs::write(file("code", at), code.to_string()).unwrap();
    }
}

/// The real root, laid out anew, and held by one test at a time.
struct World {
    runner: &'static Runner,
    _held: MutexGuard<'static, ()>,
}

/// The place, or the end of the test, which says why.
macro_rules! world {
    () => {
        match runner() {
            Ok(runner) => World::new(runner),
            Err(why) => {
                $crate::jail::skipped(module_path!(), why);
                return;
            }
        }
    };
}

impl World {
    fn new(runner: &'static Runner) -> Self {
        static ONE: Mutex<()> = Mutex::new(());
        let held = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let world = Self {
            runner,
            _held: held,
        };
        if Path::new(TOP).exists() {
            std::fs::remove_dir_all(TOP).unwrap();
        }
        std::fs::create_dir(TOP).unwrap();
        world.lay_out();
        world
    }

    /// Everything under `TOP`, which is there: the administrators', and
    /// every user's to read.
    fn lay_out(&self) {
        secured(
            TOP,
            "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)",
        );
        std::fs::write(Path::new(TOP).join(MARK), "").unwrap();
        for folder in ["profiles", "secrets", "snapshots", "audit\\bookshop"] {
            std::fs::create_dir_all(Path::new(ROOT).join(folder)).unwrap();
        }
        for name in ["shop", "reports"] {
            tabletist_db::fixtures::write_sqlite_bookshop(Path::new(&snapshot_at(name))).unwrap();
        }
        std::fs::write(POLICY, "version = 1\n").unwrap();
        std::fs::write(profile_at("bookshop"), self.bookshop("")).unwrap();
        std::fs::create_dir(self.log_at("bookshop")).unwrap();
        // What this account makes is its own, not the administrators'.
        icacls(
            ROOT,
            &["/setowner", &format!("*{ADMINISTRATORS}"), "/T", "/Q"],
        );
        self.audit("bookshop");
    }

    /// The shared profile, for this system's user and places.
    fn bookshop(&self, audit: &str) -> String {
        self.placed(bookshop_profile(audit))
    }

    /// `profile` for this system's user and places.
    fn placed(&self, profile: String) -> String {
        profile
            .replace(
                "allowed_uids = [1000]",
                &format!("allowed_sids = [\"{}\"]", self.runner.sid),
            )
            .replace(
                "/srv/tabletist/snapshots/",
                &format!("{ROOT}\\snapshots\\").replace('\\', "\\\\"),
            )
    }

    fn put(&self, at: &str, bytes: impl AsRef<[u8]>) {
        let _ = std::fs::remove_file(at);
        std::fs::write(at, bytes).unwrap();
        owned_by(at, ADMINISTRATORS);
    }

    fn profile(&self, name: &str, text: &str) {
        self.put(&profile_at(name), text);
    }

    fn log_at(&self, profile: &str) -> String {
        format!("{AUDIT}\\{profile}\\{}", self.runner.sid)
    }

    /// The access the design gives the workload on its audit folder: to
    /// list it and make files there, which are then its own.
    fn audit(&self, profile: &str) {
        let sid = &self.runner.sid;
        secured(
            &self.log_at(profile),
            &format!(
                "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200ab;;;{sid})(A;OIIO;FA;;;{sid})"
            ),
        );
    }

    /// The program under test where the user may run it. The desktop's
    /// console program goes beside it, as a release ships them.
    fn program(&self) -> PathBuf {
        static COPIED: OnceLock<PathBuf> = OnceLock::new();
        COPIED
            .get_or_init(|| {
                let from = PROGRAM.binary();
                let folder = self.runner.dir.join(from.file_stem().unwrap());
                std::fs::create_dir_all(&folder).unwrap();
                let to = folder.join(from.file_name().unwrap());
                std::fs::copy(&from, &to).unwrap();
                if PROGRAM.asks_the_app_without_leading {
                    let console = std::env::var_os("TABLETIST_NATIVE_CONSOLE")
                        .expect("the script builds the console program");
                    std::fs::copy(console, to.with_extension("com")).unwrap();
                }
                to
            })
            .clone()
    }

    fn job(&self, leading: &[&str], arguments: &[&str]) -> Job {
        let words: Vec<&str> = leading.iter().chain(arguments).copied().collect();
        Job::new(self.program(), &words)
    }

    /// What each of `jobs` said, all run at once as the user.
    fn run_all(&self, jobs: &[Job]) -> Vec<Output> {
        self.run_all_as(&self.runner.user, jobs)
    }

    /// The same as `user`, one of the script's two.
    fn run_all_as(&self, user: &str, jobs: &[Job]) -> Vec<Output> {
        let dir = tempfile::Builder::new()
            .prefix("jobs")
            .tempdir_in(&self.runner.dir)
            .unwrap();
        let agent = dir.path().join("agent.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &agent).unwrap();
        let written: Vec<Value> = jobs
            .iter()
            .map(|job| {
                value!({
                    "program": job.program, "arguments": job.arguments,
                    "stdin": job.stdin, "variables": job.variables,
                })
            })
            .collect();
        std::fs::write(
            dir.path().join("jobs.json"),
            serde_json::to_vec(&written).unwrap(),
        )
        .unwrap();
        // Its exit code is PowerShell's to judge: the test harness in it, and
        // what it runs, may write on the same output. `Start-Process` with a
        // credential looks its process up again by its id, and has no exit
        // code to give for one that ended before that: `Process.Start` keeps
        // the handle the system made the process with. The user is given no
        // variable of this process, the password least of all.
        powershell(
            "$start = New-Object System.Diagnostics.ProcessStartInfo\n\
             $start.FileName = $env:AGENT\n\
             $start.Arguments = 'native::agent --exact --ignored --nocapture'\n\
             $start.WorkingDirectory = $env:AGENT_DIR\n\
             $start.Domain = $env:COMPUTERNAME\n\
             $start.UserName = $env:AGENT_USER\n\
             $start.Password = ConvertTo-SecureString $env:TABLETIST_NATIVE_PASSWORD -AsPlainText -Force\n\
             $start.LoadUserProfile = $true\n\
             $start.UseShellExecute = $false\n\
             $start.CreateNoWindow = $true\n\
             $start.RedirectStandardOutput = $true\n\
             $start.RedirectStandardError = $true\n\
             $agent = [System.Diagnostics.Process]::Start($start)\n\
             $said = $agent.StandardOutput.ReadToEndAsync(), $agent.StandardError.ReadToEndAsync()\n\
             $ended = $agent.WaitForExit(120000)\n\
             if (-not $ended) { $agent.Kill() }\n\
             foreach ($text in $said) {\n\
               if ($text.Wait(10000)) { [Console]::Out.Write($text.Result) }\n\
               else { [Console]::Out.WriteLine('an output of the agent is held still') }\n\
             }\n\
             if (-not $ended) { throw 'the agent did not end' }\n\
             $code = $agent.ExitCode\n\
             if ($null -eq $code) { throw 'the agent ended with no exit code' }\n\
             if ($code -ne 0) { throw \"the agent ended with $code\" }",
            &[
                ("AGENT", agent.to_str().unwrap()),
                ("AGENT_USER", user),
                ("AGENT_DIR", dir.path().to_str().unwrap()),
            ],
        );
        (0..jobs.len())
            .map(|at| {
                let read = |name: &str| std::fs::read(dir.path().join(format!("{name}.{at}")));
                let code = String::from_utf8(read("code").unwrap()).unwrap();
                let code: i32 = code.parse().unwrap();
                let output = Output {
                    status: ExitStatus::from_raw(code.cast_unsigned()),
                    stdout: read("out").unwrap(),
                    stderr: read("err").unwrap(),
                };
                for said in [&output.stdout, &output.stderr] {
                    assert!(
                        !String::from_utf8_lossy(said).contains(SENTINEL),
                        "{output:?}"
                    );
                }
                output
            })
            .collect()
    }

    fn run_job(&self, job: Job) -> Output {
        self.run_all(&[job]).remove(0)
    }

    fn run(&self, profile: &str, ask: &[&str]) -> Output {
        self.run_job(self.job(PROGRAM.leading(), &args(profile, ask)))
    }

    /// The exit code and error of an ask that is refused.
    fn refusal(&self, profile: &str, ask: &[&str]) -> (Option<i32>, String) {
        let mut ask = ask.to_vec();
        ask.extend(["--format", "json"]);
        let output = self.run(profile, &ask);
        assert!(output.stdout.is_empty(), "{ask:?}: {output:?}");
        refused(&output)
    }

    /// Whether the profile is served: a read is answered.
    fn served(&self) -> bool {
        self.run("bookshop", &["query", "shop", "SELECT 1 AS one"])
            .status
            .success()
    }

    /// What `doctor` says, whole, its `\\` as they are read.
    fn doctor(&self) -> String {
        let output = self.run("bookshop", &["doctor", "--format", "json"]);
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .replace("\\\\", "\\")
        .replace("\": ", "\":")
    }

    /// The entries of `profile`'s log, copied out.
    fn logged(&self, profile: &str) -> Vec<tabletist_access::Entry> {
        let out = tempfile::tempdir().unwrap();
        for entry in std::fs::read_dir(self.log_at(profile)).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), out.path().join(entry.file_name())).unwrap();
        }
        let file = out.path().join("audit.sqlite3");
        if !file.exists() {
            return Vec::new();
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                tabletist_access::Log::open_to_read(&file)
                    .unwrap()
                    .unwrap()
                    .latest(1_000)
                    .await
                    .unwrap()
            })
    }
}

fn profile_at(name: &str) -> String {
    format!("{ROOT}\\profiles\\{name}.toml")
}

fn snapshot_at(name: &str) -> String {
    format!("{ROOT}\\snapshots\\{name}.sqlite3")
}

const UNTRUSTED: (Option<i32>, &str) = (Some(3), "profile_untrusted");
const FORBIDDEN: (Option<i32>, &str) = (Some(3), "administrator_forbids");
const UNLOGGED: (Option<i32>, &str) = (Some(3), "audit_unavailable");
const UNAVAILABLE: (Option<i32>, &str) = (Some(9), "connection_unavailable");

/// `found` is the refusal `wanted`.
fn is(found: &(Option<i32>, String), wanted: (Option<i32>, &str)) -> bool {
    (found.0, found.1.as_str()) == wanted
}

/// A command the user's process cannot start ends that process with an error
/// of its own, and the test with it: its output is not read, its code is.
#[test]
fn an_agent_that_fails_fails_its_test() {
    let world = world!();
    let nowhere = world.runner.dir.join("no such program.exe");
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        world.run_job(Job::new(&nowhere, &[]))
    }))
    .unwrap_err();
    let why = failed.downcast_ref::<String>().unwrap();
    assert!(why.contains("the agent ended with 101"), "{why}");
}

/// The answers are Linux's, but for the publications' tokens: a token
/// binds its snapshot's path, which is another here.
#[test]
fn the_answers_are_linuxs() {
    let world = world!();
    let untokened = |text: &str| -> Vec<String> {
        text.lines()
            .map(|line| match line.split_once("pub_") {
                Some((before, after)) => format!(
                    "{before}pub_*{}",
                    after.trim_start_matches(|c: char| c.is_ascii_hexdigit())
                ),
                None => line.to_owned(),
            })
            .collect()
    };
    let given = untokened(&transcript::given(PROGRAM, |ask| {
        world.run("bookshop", ask)
    }));
    let expected = untokened(transcript::EXPECTED);
    for (at, (now, was)) in given.iter().zip(&expected).enumerate() {
        assert_eq!(now, was, "line {}", at + 1);
    }
    assert_eq!(given.len(), expected.len());
}

#[test]
fn doctor_reads_and_published_runs_are_served() {
    let world = world!();
    let report = json(&world.run("bookshop", &["doctor", "--format", "json"]));
    assert_eq!(report["status"], "ready", "{report}");
    assert_eq!(report["connections_served"], 2);
    let snapshot = std::fs::read(snapshot_at("shop")).unwrap();
    let one = json(&world.run("bookshop", &["query", "shop", "SELECT 1 AS one"]));
    assert_eq!(one["rows"][0][0], 1, "{one}");
    let bound = json(&world.run(
        "bookshop",
        &["run", "shop", "books_by_author", "--param", "author=1"],
    ));
    assert!(!bound["rows"].as_array().unwrap().is_empty(), "{bound}");
    assert_eq!(std::fs::read(snapshot_at("shop")).unwrap(), snapshot);

    let inspected = json(&world.run("bookshop", &["queries", "reports", "titles"]));
    let token = inspected["publication"].as_str().unwrap().to_owned();
    let pinned = [
        "run",
        "reports",
        "titles",
        "--publication",
        &token,
        "--revision",
        "1",
    ];
    let run = json(&world.run("bookshop", &pinned));
    assert_eq!(run["rows"].as_array().unwrap().len(), 12, "{run}");
    // SQL of the caller's own, on a connection of published queries.
    let own = world.refusal("bookshop", &["query", "reports", "SELECT 1"]);
    assert!(is(&own, (Some(5), "operations_only")), "{own:?}");
    // The administrator changes the SQL: the pin names nothing now.
    world.profile(
        "bookshop",
        &world.bookshop("").replace(
            "SELECT title FROM books ORDER BY id\"",
            "SELECT title FROM books ORDER BY title\"",
        ),
    );
    let stale = world.refusal("bookshop", &pinned);
    assert!(is(&stale, (Some(5), "query_changed")), "{stale:?}");
}

/// A DuckDB snapshot, on this system's own files and locks: read, a
/// published query run, its bytes as they were, and not opened with a file
/// DuckDB would replay beside it.
#[test]
fn a_duckdb_snapshot_is_served() {
    let world = world!();
    let at = format!("{ROOT}\\snapshots\\sales.duckdb");
    let dir = tempfile::tempdir().unwrap();
    let made = dir.path().join("sales.duckdb");
    tabletist_db::fixtures::write_duckdb_bookshop(&made).unwrap();
    let bytes = std::fs::read(made).unwrap();
    world.put(&at, &bytes);
    world.profile("bookshop", &world.placed(duckdb_profile()));
    let report = json(&world.run("bookshop", &["doctor", "--format", "json"]));
    assert_eq!(report["status"], "ready", "{report}");
    let count = ["query", "sales", "SELECT count(*) AS n FROM books"];
    let answer = json(&world.run("bookshop", &count));
    assert_eq!(answer["rows"][0][0], 12, "{answer}");
    let run = ["run", "published", "books_by_author", "--param", "author=1"];
    let run = json(&world.run("bookshop", &run));
    assert_eq!(run["rows"].as_array().unwrap().len(), 2, "{run}");
    let file = "SELECT * FROM read_text('sales.duckdb')";
    assert!(
        !world
            .run("bookshop", &["query", "sales", file])
            .status
            .success()
    );
    let guarded = ["query", "guarded", "SELECT 1 AS one"];
    assert_eq!(world.run("bookshop", &guarded).status.code(), Some(9));
    assert!(bytes == std::fs::read(&at).unwrap());
    for suffix in [".wal", ".wal.checkpoint", ".wal.recovery"] {
        let beside = format!("{at}{suffix}");
        world.put(&beside, "");
        let refused = world.refusal("bookshop", &count);
        assert!(
            is(&refused, (Some(9), "connection_unavailable")),
            "{refused:?}"
        );
        std::fs::remove_file(&beside).unwrap();
    }
    assert!(world.run("bookshop", &count).status.success());
}

/// Each way a profile or a folder above it could be someone else's.
#[test]
fn an_unsafe_profile_or_parent_is_refused() {
    let world = world!();
    let at = profile_at("bookshop");
    let user = world.runner.sid.as_str();
    let folder = format!("{ROOT}\\profiles");
    assert!(world.served());
    for (object, who, right) in [
        (at.as_str(), user, "(WD)"),
        (&at, USERS, "(DE)"),
        (&at, user, "(WDAC)"),
        (&at, USERS, "(WO)"),
        (&folder, user, "(WD)"),
        (&folder, USERS, "(DC)"),
        (ROOT, user, "(AD)"),
        (TOP, USERS, "(DC)"),
        (TOP, user, "(WA)"),
    ] {
        // `Users` may read from the start: their entry is put back.
        grant(object, who, right);
        let found = world.refusal("bookshop", &["connections"]);
        revoke(object, who);
        if who == USERS {
            grant(
                object,
                USERS,
                if object == at { "(RX)" } else { "(OI)(CI)(RX)" },
            );
        }
        assert!(is(&found, UNTRUSTED), "{object} {right}: {found:?}");
        assert!(world.served(), "{object} {right} put back");
    }
    for object in [at.as_str(), &folder, ROOT, TOP] {
        owned_by(object, user);
        let found = world.refusal("bookshop", &["connections"]);
        owned_by(object, ADMINISTRATORS);
        assert!(is(&found, UNTRUSTED), "{object}: {found:?}");
    }
    // A link, a second name, and one too large.
    std::os::windows::fs::symlink_file(&at, profile_at("linked")).unwrap();
    world.profile("large", &"#".repeat(262_145));
    for name in ["linked", "large"] {
        let found = world.refusal(name, &["connections"]);
        assert!(is(&found, UNTRUSTED), "{name}: {found:?}");
    }
    let second = format!("{ROOT}\\second");
    std::fs::hard_link(&at, &second).unwrap();
    let found = world.refusal("bookshop", &["connections"]);
    assert!(is(&found, UNTRUSTED), "{found:?}");
    std::fs::remove_file(second).unwrap();
    // A junction in the place of a folder.
    let kept = format!("{ROOT}\\kept");
    std::fs::rename(&folder, &kept).unwrap();
    let made = Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J", &folder, &kept])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let found = world.refusal("bookshop", &["connections"]);
    assert!(is(&found, UNTRUSTED), "{found:?}");
    std::fs::remove_dir(&folder).unwrap();
    std::fs::rename(&kept, &folder).unwrap();
    assert!(world.served());
}

/// A user may make `ProgramData\Tabletist` before an administrator does:
/// whatever is laid out in it after, it is refused.
#[test]
fn a_root_a_user_made_first_is_refused() {
    let world = world!();
    std::fs::remove_dir_all(TOP).unwrap();
    let made = world.run_job(Job::new("cmd.exe", &["/d", "/c", "mkdir", TOP]));
    assert!(made.status.success(), "{made:?}");
    // The administrator tightens the list and leaves the owner.
    world.lay_out();
    owned_by(TOP, &world.runner.sid);
    let found = world.refusal("bookshop", &["connections"]);
    assert!(is(&found, UNTRUSTED), "{found:?}");
    let doctor = world.doctor();
    assert!(doctor.contains("is not owned by"), "{doctor}");
}

#[test]
fn a_malformed_or_missing_configuration_has_its_code() {
    let world = world!();
    let sid = &world.runner.sid;
    for (name, text, code) in [
        ("broken", "version = [".to_owned(), "profile_invalid"),
        (
            "unknown",
            format!("version = 1\nallowed_sids = [\"{sid}\"]\nx = \"{SENTINEL}\"\n"),
            "profile_invalid",
        ),
        (
            "uids",
            "version = 1\nallowed_uids = [1000]\n".to_owned(),
            "profile_invalid",
        ),
        (
            "other",
            format!("version = 1\nallowed_sids = [\"{sid}1\"]\n"),
            "profile_not_allowed",
        ),
    ] {
        world.profile(name, &text);
        let found = world.refusal(name, &["connections"]);
        assert!(is(&found, (Some(3), code)), "{name}: {found:?}");
    }
    let none = world.refusal("none", &["connections"]);
    assert!(is(&none, (Some(3), "unknown_profile")), "{none:?}");
    // The database: not at rest, writable, in use, gone.
    let ask = ["tables", "shop"];
    let shop = snapshot_at("shop");
    let journal = format!("{shop}-journal");
    world.put(&journal, "");
    let found = world.refusal("bookshop", &ask);
    assert!(is(&found, UNAVAILABLE), "{found:?}");
    std::fs::remove_file(journal).unwrap();
    grant(&shop, &world.runner.sid, "(WD)");
    let found = world.refusal("bookshop", &ask);
    assert!(is(&found, UNAVAILABLE), "{found:?}");
    revoke(&shop, &world.runner.sid);
    {
        let _writer = std::fs::OpenOptions::new().write(true).open(&shop).unwrap();
        let found = world.refusal("bookshop", &ask);
        assert!(is(&found, UNAVAILABLE), "{found:?}");
    }
    assert!(world.served());
    std::fs::remove_file(&shop).unwrap();
    let found = world.refusal("bookshop", &ask);
    assert!(is(&found, UNAVAILABLE), "{found:?}");
    assert!(!Path::new(&shop).exists(), "a missing file is never made");
}

#[test]
fn the_administrators_policy_must_be_there_and_is_kept() {
    let world = world!();
    std::fs::remove_file(POLICY).unwrap();
    for ask in [&["connections"][..], &["query", "shop", "SELECT 1"]] {
        let found = world.refusal("bookshop", ask);
        assert!(is(&found, FORBIDDEN), "{ask:?}: {found:?}");
    }
    let doctor = world.doctor();
    assert!(
        doctor.contains(&format!("{POLICY} is not there")),
        "{doctor}"
    );
    assert!(!doctor.contains("\"status\":\"ready\""), "{doctor}");
    for text in ["version = [", "version = 1\n[agents]\nallowed = false\n"] {
        world.put(POLICY, text);
        let found = world.refusal("bookshop", &["connections"]);
        assert!(is(&found, FORBIDDEN), "{text}: {found:?}");
    }
    world.put(POLICY, "version = 1\n");
    assert!(world.served());
    grant(POLICY, &world.runner.sid, "(WD)");
    let found = world.refusal("bookshop", &["connections"]);
    assert!(is(&found, FORBIDDEN), "{found:?}");
    // A rule for one snapshot, by its path: the other is Off.
    world.put(
        POLICY,
        format!(
            "version = 1\n[[rules]]\nname = \"reports\"\n\
             match = {{ driver = \"sqlite\", path = '{}' }}\naccess_max = \"published\"\n",
            snapshot_at("reports")
        ),
    );
    let off = world.refusal("bookshop", &["tables", "shop"]);
    assert!(is(&off, (Some(4), "unknown_connection")), "{off:?}");
    let listed = json(&world.run("bookshop", &["connections"]));
    assert_eq!(listed["connections"].as_array().unwrap().len(), 1);
    assert_eq!(listed["connections"][0]["name"], "reports", "{listed}");
}

/// The caller's own environment moves nothing.
#[test]
fn no_variable_moves_the_root() {
    let world = world!();
    let elsewhere = world.runner.dir.to_str().unwrap();
    let mut job = world.job(
        PROGRAM.leading(),
        &args("bookshop", &["connections", "--format", "json"]),
    );
    for name in ["ProgramData", "ALLUSERSPROFILE", "SystemDrive"] {
        job = job.with(name, elsewhere);
    }
    let listed = json(&world.run_job(job));
    assert_eq!(listed["connections"].as_array().unwrap().len(), 2);
}

/// Another case of a letter opens the same snapshot, and a policy's rule
/// would not match it.
#[test]
fn another_spelling_of_a_path_is_refused_and_the_systems_said() {
    let world = world!();
    let written = ROOT.replace('\\', "\\\\");
    world.profile(
        "bookshop",
        &world
            .bookshop("")
            .replace(&written, &written.replace("Data", "data")),
    );
    let found = world.refusal("bookshop", &["tables", "shop"]);
    assert!(is(&found, UNAVAILABLE), "{found:?}");
    let doctor = world.doctor();
    assert!(doctor.contains(r"write C:\ProgramData"), "{doctor}");
}

/// A password file the user may read, by an entry of its own. No server is
/// there: a file that can be used goes on to a connection that is refused.
#[test]
fn a_password_file_is_the_users_to_read_and_nobody_elses() {
    let world = world!();
    let sid = world.runner.sid.as_str();
    world.profile(
        "bookshop",
        &format!(
            "version = 1\nallowed_sids = [\"{sid}\"]\n[connections.db]\nengine = \"postgres\"\n\
             host = \"127.0.0.1\"\nport = 9\ndatabase = \"bookshop\"\nuser = \"tabletist_ci\"\n\
             password_file = 'secrets\\db'\ntls = \"disable\"\naccess = \"read\"\n"
        ),
    );
    let secret = format!("{ROOT}\\secrets\\db");
    world.put(&secret, format!("{SENTINEL}\r\n"));
    // As the folder gives it, every user may read it.
    let doctor = world.doctor();
    assert!(doctor.contains("others may read the password"), "{doctor}");
    // The administrators' alone: this user cannot open it.
    icacls(&secret, &["/inheritance:d"]);
    revoke(&secret, USERS);
    let doctor = world.doctor();
    assert!(doctor.contains("cannot be read"), "{doctor}");
    grant(&secret, sid, "(R)");
    let doctor = world.doctor();
    assert!(doctor.contains("\"status\":\"ready\""), "{doctor}");
    let found = world.refusal("bookshop", &["query", "db", "SELECT 1"]);
    assert!(is(&found, UNAVAILABLE), "{found:?}");
}

#[test]
fn sixteen_processes_at_once_share_one_log() {
    let world = world!();
    let jobs: Vec<Job> = (0..16)
        .map(|n| {
            let sql = format!("SELECT {n} AS n");
            let ask = ["query", "shop", &sql, "--format", "json"];
            world.job(PROGRAM.leading(), &args("bookshop", &ask))
        })
        .collect();
    for output in world.run_all(&jobs) {
        assert!(output.status.success(), "{output:?}");
    }
    let logged = world.logged("bookshop");
    assert_eq!(logged.len(), 16, "{logged:?}");
    assert!(logged.iter().all(|entry| entry.transport == "standalone"));
}

#[test]
fn an_audit_log_that_cannot_be_used_refuses_before_anything_runs() {
    let world = world!();
    let log = world.log_at("bookshop");
    let file = format!("{log}\\audit.sqlite3");
    let sid = world.runner.sid.as_str();
    let ask = ["query", "shop", "SELECT 1"];
    let unlogged = |what: &str| {
        let found = world.refusal("bookshop", &ask);
        assert!(is(&found, UNLOGGED), "{what}: {found:?}");
    };
    assert!(world.served());
    grant(&log, USERS, "(R)");
    unlogged("others may list the folder");
    world.audit("bookshop");
    grant(&log, sid, "(DE)");
    unlogged("the user may remove the folder");
    world.audit("bookshop");
    owned_by(&log, sid);
    unlogged("the folder is the user's");
    owned_by(&log, ADMINISTRATORS);
    grant(&file, USERS, "(R)");
    unlogged("others may read the log");
    revoke(&file, USERS);
    let second = format!("{ROOT}\\second");
    std::fs::hard_link(&file, &second).unwrap();
    unlogged("the log has another name");
    std::fs::remove_file(second).unwrap();
    assert!(world.served());
    // The user makes files there, and cannot take the folder away.
    let taken = world.run_job(Job::new(
        "cmd.exe",
        &["/d", "/c", "move", &log, &format!("{log}.kept")],
    ));
    assert!(!taken.status.success(), "{taken:?}");
    assert!(Path::new(&log).is_dir());
    std::fs::remove_dir_all(&log).unwrap();
    unlogged("no folder");
    // Not required: answered, and said once.
    world.profile("bookshop", &world.bookshop("required = false"));
    let output = world.run("bookshop", &ask);
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(said.matches("not in the audit log").count(), 1, "{said}");
}

#[test]
fn a_timeout_ends_as_it_should() {
    let world = world!();
    let timeout = world.refusal("bookshop", &["run", "reports", "slow"]);
    assert!(is(&timeout, (Some(7), "timeout")), "{timeout:?}");
    assert_eq!(world.logged("bookshop")[0].result, "timeout");
}

/// This process is an administrator's and elevated: the profile names its
/// user, and it is refused all the same.
#[test]
fn an_elevated_process_is_refused() {
    let world = world!();
    let whoami = Command::new("whoami")
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&whoami.stdout).into_owned();
    let own = said.trim().rsplit('"').nth(1).unwrap();
    world.profile(
        "bookshop",
        &world
            .bookshop("")
            .replace("allowed_sids = [", &format!("allowed_sids = [\"{own}\", ")),
    );
    let ask = args("bookshop", &["connections", "--format", "json"]);
    let output = Command::new(world.program())
        .args(PROGRAM.leading())
        .args(ask)
        .output()
        .unwrap();
    let found = refused(&output);
    assert!(is(&found, (Some(3), "profile_not_allowed")), "{output:?}");
    assert!(world.served(), "and the ordinary user it names is served");
}

/// An administrator's process that is not elevated, which UAC starts for
/// them, could take the rights of one that is: the profile names its user,
/// and it is refused.
#[test]
fn an_administrator_who_is_not_elevated_is_refused() {
    let world = world!();
    let own = &world.runner.administrator_sid;
    world.profile(
        "bookshop",
        &world
            .bookshop("")
            .replace("allowed_sids = [", &format!("allowed_sids = [\"{own}\", ")),
    );
    let ask = |words: &[&str]| world.job(PROGRAM.leading(), &args("bookshop", words));
    let found = world.run_all_as(
        &world.runner.administrator,
        &[
            Job::new("whoami.exe", &["/groups", "/fo", "csv", "/nh"]),
            ask(&["connections", "--format", "json"]),
            ask(&["query", "shop", "SELECT 1 AS one", "--format", "json"]),
            ask(&["doctor", "--format", "json"]),
        ],
    );
    // The token is the filtered one: in Administrators, at the medium level.
    let groups = String::from_utf8_lossy(&found[0].stdout);
    for sid in [ADMINISTRATORS, "S-1-16-8192"] {
        assert!(groups.contains(&format!("\"{sid}\"")), "{sid}: {groups}");
    }
    for output in &found[1..3] {
        assert!(output.stdout.is_empty(), "{output:?}");
        let why = refused(output);
        assert!(is(&why, (Some(3), "profile_not_allowed")), "{output:?}");
    }
    assert!(!found[3].status.success(), "{:?}", found[3]);
    let said = [&found[3].stdout[..], &found[3].stderr[..]].concat();
    let said = String::from_utf8_lossy(&said);
    assert!(said.contains("profile_not_allowed"), "{said}");
    assert!(world.served(), "and the ordinary user it names is served");
}

/// Input with Windows' line ends, and what a shell is given back. In the
/// desktop's folder `tabletist` is `tabletist.com`, as a release has it.
#[test]
fn shells_run_it_with_input_and_get_its_exit_code() {
    let world = world!();
    let program = world.program();
    let name = program.file_stem().unwrap().to_str().unwrap();
    let mut path = program.parent().unwrap().as_os_str().to_owned();
    path.push(";");
    path.push(std::env::var_os("PATH").unwrap());
    let path = path.to_str().unwrap();
    let lead = PROGRAM.leading().join(" ");
    let line = |rest: &str| format!("{name} {lead} --profile bookshop {rest} --format json");
    let cmd = |rest: &str| {
        let mut words = vec!["/d", "/c"];
        let line = line(rest);
        words.extend(line.split_whitespace());
        Job::new("cmd.exe", &words).with("PATH", path)
    };
    let powershell = |rest: &str| {
        let script = format!("{}; exit $LASTEXITCODE", line(rest));
        Job::new(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        )
        .with("PATH", path)
    };
    let mut sql = cmd("query shop --stdin");
    sql.stdin = "SELECT count(*) AS n\r\nFROM books\r\n".to_owned();
    let mut values = cmd("run shop books_by_author --params-stdin");
    values.stdin = "{\r\n  \"author\": 1\r\n}\r\n".to_owned();
    let found = world.run_all(&[
        Job::new("where.exe", &[name]).with("PATH", path),
        sql,
        values,
        cmd("tables nothing"),
        powershell("tables nothing"),
        powershell("tables shop"),
    ]);
    let first = String::from_utf8_lossy(&found[0].stdout).into_owned();
    let first = first.lines().next().unwrap().to_lowercase();
    let wanted = if PROGRAM.asks_the_app_without_leading {
        ".com"
    } else {
        ".exe"
    };
    assert!(first.ends_with(wanted), "{first}");
    assert_eq!(json(&found[1])["rows"][0][0], 12);
    assert!(!json(&found[2])["rows"].as_array().unwrap().is_empty());
    for refusal in &found[3..5] {
        assert_eq!(refusal.status.code(), Some(4), "{refusal:?}");
    }
    assert_eq!(found[5].status.code(), Some(0), "{:?}", found[5]);
}

/// Standalone never asks the app, and the desktop program without
/// `--standalone` never serves a profile. What the app alone does is
/// refused with a profile that serves: nothing given is said back, and the
/// audit log has none of it.
#[test]
fn neither_mode_falls_back_to_the_other() {
    let world = world!();
    let sql = format!("SELECT '{SENTINEL}'");
    let asks = [
        &["mcp"][..],
        &["propose", SENTINEL, "--json-stdin"],
        &["proposal", SENTINEL],
        &["keys", "shop", "--pattern", SENTINEL],
        &["inspect", "shop", SENTINEL],
        &["ttl", "shop", SENTINEL],
        &["query", "shop", &sql, "--reference"],
        &["describe", "shop", "books", "--investigation", SENTINEL],
        &["serve"],
        &["service", "start"],
        &["service", "status"],
    ];
    // One start of the user's process for them all, which finds the sentinel
    // in no stream.
    let jobs = asks.map(|ask| world.job(PROGRAM.leading(), &args("bookshop", ask)));
    for (ask, output) in asks.iter().zip(world.run_all(&jobs)) {
        let found = refused(&output);
        assert!(
            is(&found, (Some(2), "not_in_standalone")),
            "{ask:?}: {output:?}"
        );
        assert!(output.stdout.is_empty(), "{ask:?}: {output:?}");
    }
    assert!(world.logged("bookshop").is_empty());
    let connections = ["connections", "--format", "json"];
    if PROGRAM.asks_the_app_without_leading {
        let output = world.run_job(world.job(&[], &connections));
        assert!(
            is(&refused(&output), (Some(3), "not_running")),
            "{output:?}"
        );
    }
    // With no profile it serves nothing, though one is there, which serves
    // and whose log takes what is served.
    let read = args("bookshop", &["query", "shop", "SELECT 1 AS one"]);
    let found = world.run_all(&[
        world.job(PROGRAM.leading(), &connections),
        world.job(PROGRAM.leading(), &read),
    ]);
    assert!(is(&refused(&found[0]), (Some(2), "invalid_arguments")));
    assert!(!untimed(&found[0].stderr).contains("bookshop"));
    assert!(found[1].status.success(), "{:?}", found[1]);
    assert_eq!(world.logged("bookshop").len(), 1);
}

/// The website's page, whose helper is run here as it is written.
const GUIDE: &str = include_str!("../../../../docs/src/content/docs/standalone-command-line.md");

/// The guide's lines that make the profile ready, run as they are written:
/// a snapshot in the root is on the drive Windows is on, however its path is
/// quoted, the user is in, and the file is UTF-8 with no mark before it.
#[test]
fn the_guides_profile_is_on_the_systems_drive() {
    let start = GUIDE.find("    $text = (Get-Content ci.toml").unwrap();
    let end = start + GUIDE[start..].find("    Publish-Held").unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("profiles")).unwrap();
    let given = "\u{feff}allowed_sids = [\"S-1-5-21-1\"]\r\n\
                 title = \"Каталог é\"\r\n\
                 a = 'C:\\ProgramData\\Tabletist\\Standalone\\snapshots\\ci\\a.sqlite3'\r\n\
                 b = \"C:\\\\ProgramData\\\\Tabletist\\\\Standalone\\\\snapshots\\\\ci\\\\b.sqlite3\"\r\n\
                 c = 'E:\\elsewhere\\c.sqlite3'\r\n";
    std::fs::write(dir.path().join("ci.toml"), given).unwrap();
    powershell(
        "Set-Location -LiteralPath $env:AT\n\
         $sid = 'S-1-5-21-2'\n\
         $drive = $env:DRIVE\n\
         $root = $env:AT\n\
         . ([scriptblock]::Create($env:STEP))",
        &[
            ("AT", dir.path().to_str().unwrap()),
            ("DRIVE", "D:"),
            ("STEP", &GUIDE[start..end]),
        ],
    );
    let ready = std::fs::read(dir.path().join("profiles\\ci.toml.new")).unwrap();
    assert_eq!(
        String::from_utf8(ready).unwrap().replace('\r', ""),
        "allowed_sids = [\"S-1-5-21-2\"]\n\
         title = \"Каталог é\"\n\
         a = 'D:\\ProgramData\\Tabletist\\Standalone\\snapshots\\ci\\a.sqlite3'\n\
         b = \"D:\\\\ProgramData\\\\Tabletist\\\\Standalone\\\\snapshots\\\\ci\\\\b.sqlite3\"\n\
         c = 'E:\\elsewhere\\c.sqlite3'\n"
    );
}

/// What the guide's `New-Held` says of a folder it is asked to make: `made`,
/// or why it stopped.
fn new_held(at: &str, sddl: &str) -> String {
    let helper = GUIDE
        .split("```powershell\n")
        .skip(1)
        .map(|block| block.split_once("```").unwrap().0)
        .find(|block| block.contains("function New-Held"))
        .unwrap();
    let said = powershell(
        ". ([scriptblock]::Create($env:HELPER))\n\
         try { New-Held $env:AT $env:SDDL; 'made' } catch { \"$_\" }",
        &[("HELPER", helper), ("AT", at), ("SDDL", sddl)],
    );
    String::from_utf8(said.stdout).unwrap().trim().to_owned()
}

/// The owner, group and access control list of `at`.
fn sddl_of(at: &str) -> String {
    let said = powershell(
        "[System.IO.Directory]::GetAccessControl($env:AT).Sddl",
        &[("AT", at)],
    );
    let sddl = String::from_utf8(said.stdout).unwrap();
    // Whether an inherited part was ever worked out says nothing here.
    sddl.trim().replace("D:PAI(", "D:P(")
}

/// Removes a folder a test made beside `TOP`.
struct Removed(String);

impl Drop for Removed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The guide's helper makes a folder with its owner and list, and takes no
/// name that is there, whatever is there: its owner, list and content stay.
#[test]
fn the_guides_helper_makes_a_folder_or_changes_nothing() {
    const HELD: &str = "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";
    const OTHER: &str = "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
    let world = world!();
    let dir = tempfile::Builder::new()
        .prefix("held")
        .tempdir_in(&world.runner.dir)
        .unwrap();
    let at = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
    let taken = |what: &str, at: &str| {
        let said = new_held(at, OTHER);
        assert!(
            said.starts_with(&format!("{at} is there already")),
            "{what}: {said}"
        );
    };

    let made = at("made");
    assert_eq!(new_held(&made, HELD), "made");
    assert_eq!(sddl_of(&made), HELD);
    let kept = format!("{made}\\kept");
    std::fs::write(&kept, "kept").unwrap();
    taken("its own", &made);
    assert_eq!(sddl_of(&made), HELD);
    assert_eq!(std::fs::read(&kept).unwrap(), b"kept");

    let file = at("file");
    std::fs::write(&file, "a file").unwrap();
    taken("a file", &file);
    assert_eq!(std::fs::read(&file).unwrap(), b"a file");

    // A junction, to a folder and to nothing.
    for (name, there) in [("junction", true), ("dangling", false)] {
        let (link, target) = (at(name), at(&format!("{name}-target")));
        std::fs::create_dir(&target).unwrap();
        let output = Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J", &link, &target])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        if !there {
            std::fs::remove_dir(&target).unwrap();
        }
        taken(name, &link);
        assert_eq!(Path::new(&target).exists(), there, "{name}");
    }

    let below = at("missing\\below");
    let said = new_held(&below, HELD);
    assert!(said.contains("was not made: Windows error 3"), "{said}");
    assert!(!Path::new(&at("missing")).exists());

    // Asked for at once, it is made for one alone.
    let raced = at("raced");
    let said: Vec<String> = std::thread::scope(|scope| {
        let asked: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| new_held(&raced, HELD)))
            .collect();
        asked.into_iter().map(|one| one.join().unwrap()).collect()
    });
    assert_eq!(
        said.iter().filter(|said| *said == "made").count(),
        1,
        "{said:?}"
    );
}

/// `ProgramData` lets every user make a folder, so one may take the name
/// first: the guide's helper then stops, and the folder stays theirs.
#[test]
fn a_folder_a_user_made_first_is_not_taken_over() {
    let world = world!();
    let squat = Removed(format!("{TOP}-first-{}", std::process::id()));
    let output = world.run_job(Job::new(
        r"C:\Windows\System32\cmd.exe",
        &["/d", "/c", "mkdir", &squat.0],
    ));
    assert!(output.status.success(), "{output:?}");
    let before = sddl_of(&squat.0);
    assert!(
        before.contains(&format!("O:{}", world.runner.sid)),
        "{before}"
    );
    let said = new_held(&squat.0, "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
    assert!(said.contains("is there already"), "{said}");
    assert_eq!(sddl_of(&squat.0), before);
}
