//! 1Password's command line, `op`: the one way the app reads anything from
//! 1Password. It is started for the person at the desktop and for nobody
//! else, on the backend, never on the UI thread, and what it prints is
//! never logged, kept or shown.
//!
//! The program is one of a few absolute paths (`trusted`), never found
//! through the `PATH`, the working directory or a shell. It gets no `OP_*`
//! variable of the app's, so that a session, a Connect server or a service
//! account left in the environment cannot answer in place of the person's
//! own approval. Its stdout is bounded and its stderr is not read.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Child;
use tokio::sync::oneshot;

use crate::connections::onepassword::{Account, OnePassword};

pub use tabletist_db::OnePasswordFailure as Failure;

/// How long `op` may take, the person's approval included.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// The most a password may be.
pub const SECRET_MAX: usize = 64 * 1024;

/// The most a list or an item may be, as JSON.
pub const JSON_MAX: usize = 4 * 1024 * 1024;

/// How long a stopped `op` is waited for before its end is left to the
/// runtime, which reaps it.
const REAP: Duration = Duration::from_secs(2);

/// Where `op` is, and how long it may take.
#[derive(Debug, Clone)]
pub struct Cli {
    programs: Arc<[PathBuf]>,
    timeout: Duration,
    /// Variables a test puts in the environment `op` would inherit.
    #[cfg(test)]
    inherited: Vec<(std::ffi::OsString, std::ffi::OsString)>,
}

impl Cli {
    /// The `op` that is installed on this computer. A test's build has
    /// none, whatever the computer has: no test may reach a person's
    /// vaults.
    pub fn installed() -> Self {
        let programs = if cfg!(any(test, feature = "testing")) {
            Vec::new()
        } else {
            trusted()
        };
        Self::at(programs, TIMEOUT)
    }

    fn at(programs: Vec<PathBuf>, timeout: Duration) -> Self {
        Self {
            programs: programs.into(),
            timeout,
            #[cfg(test)]
            inherited: Vec::new(),
        }
    }

    /// The password at `place`, exactly as 1Password has it: white space
    /// and line endings are its own. Read again for every connection.
    pub async fn read(&self, place: &OnePassword) -> Result<String, Failure> {
        let words = [
            "--cache=false",
            "read",
            "--no-newline",
            "--account",
            place.account.as_str(),
            place.reference.as_str(),
        ];
        let printed = self.run(&words, SECRET_MAX).await?;
        let password = String::from_utf8(printed).map_err(|_| Failure::NotText)?;
        if password.is_empty() {
            return Err(Failure::Nothing);
        }
        if password.contains('\0') {
            return Err(Failure::NotText);
        }
        Ok(password)
    }

    /// What `words` (`["vault", "list"]`) prints as JSON, on `account`
    /// where one is named. `T` takes only what is needed: an item's JSON
    /// can hold its secrets, and what `T` leaves out goes with the text.
    /// Why it could not be read never quotes it.
    pub async fn json<T: serde::de::DeserializeOwned>(
        &self,
        account: Option<&Account>,
        words: &[&str],
    ) -> Result<T, Failure> {
        let mut all = vec!["--cache=false", "--format=json"];
        if let Some(account) = account {
            all.extend(["--account", account.as_str()]);
        }
        all.extend(words);
        let printed = self.run(&all, JSON_MAX).await?;
        serde_json::from_slice(&printed).map_err(|_| Failure::Unreadable)
    }

    /// The first of the places that has a program.
    fn program(&self) -> Option<&PathBuf> {
        self.programs
            .iter()
            .find(|path| path.is_absolute() && path.is_file())
    }

    /// Runs `op` with `words` and gives its stdout, at most `most` bytes.
    /// Dropping it (a tab closed, a Test forgotten) stops `op`: the task
    /// that watches it kills it and waits for its end.
    async fn run(&self, words: &[&str], most: usize) -> Result<Vec<u8>, Failure> {
        let program = self.program().ok_or(Failure::NotInstalled)?;
        let mut command = tokio::process::Command::new(program);
        command
            .args(words)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // For the runtime's own end, which drops the watching task.
            .kill_on_drop(true);
        // Its own folder: the app's working directory means nothing to it.
        if let Some(folder) = program.parent() {
            command.current_dir(folder);
        }
        #[cfg(test)]
        command.envs(self.inherited.iter().map(|(name, value)| (name, value)));
        let names = std::env::vars_os().map(|(name, _)| name);
        #[cfg(test)]
        let names = names.chain(self.inherited.iter().map(|(name, _)| name.clone()));
        for name in names.filter(|name| is_override(name)) {
            command.env_remove(name);
        }
        // No console window flashes up beside the app.
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let started = {
            let _alone = tabletist_db::starting::alone();
            command.spawn()
        };
        let child = started.map_err(|error| Failure::Start(error.to_string()))?;
        let (tell, told) = oneshot::channel();
        tokio::spawn(watch(child, most, self.timeout, tell));
        // A watch that ended without an answer gave no password.
        told.await.unwrap_or(Err(Failure::Refused))
    }
}

/// Whether `name` is a variable `op` takes its settings from.
fn is_override(name: &OsStr) -> bool {
    name.as_encoded_bytes()
        .get(..3)
        .is_some_and(|start| start.eq_ignore_ascii_case(b"OP_"))
}

/// Where 1Password's installers, its packages and its documented manual
/// installs put `op`.
fn trusted() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    let places = ["/opt/homebrew/bin/op", "/usr/local/bin/op"]
        .map(PathBuf::from)
        .to_vec();
    // The first of NixOS is the wrapper that gives `op` the group the app
    // knows it by.
    #[cfg(all(unix, not(target_os = "macos")))]
    let places = [
        "/usr/bin/op",
        "/usr/local/bin/op",
        "/run/wrappers/bin/op",
        "/run/current-system/sw/bin/op",
    ]
    .map(PathBuf::from)
    .to_vec();
    // The person's folder is asked of Windows, not of the environment.
    #[cfg(windows)]
    let places = {
        let mut places = vec![
            PathBuf::from(r"C:\Program Files\1Password CLI\op.exe"),
            PathBuf::from(r"C:\Program Files\WinGet\Links\op.exe"),
        ];
        if let Some(folders) = directories::BaseDirs::new() {
            let winget = folders.data_local_dir().join(r"Microsoft\WinGet");
            places.push(winget.join(r"Links\op.exe"));
            places.push(winget.join(
                r"Packages\AgileBits.1Password.CLI_Microsoft.Winget.Source_8wekyb3d8bbwe\op.exe",
            ));
        }
        places
    };
    #[cfg(not(any(unix, windows)))]
    let places = Vec::new();
    places
}

/// Waits for `child` and tells what it printed. Whatever ends the wait
/// early (its time, too much output, nobody waiting for the answer) kills
/// it, and it is waited for before the answer, so none is left running or
/// unreaped.
async fn watch(
    mut child: Child,
    most: usize,
    timeout: Duration,
    mut tell: oneshot::Sender<Result<Vec<u8>, Failure>>,
) {
    let ended = tokio::select! {
        ended = tokio::time::timeout(timeout, to_end(&mut child, most)) => {
            ended.unwrap_or(Err(Failure::TimedOut {
                seconds: timeout.as_secs(),
            }))
        }
        () = tell.closed() => Err(Failure::Refused),
    };
    if ended.is_err() {
        // One that has ended already cannot be killed, and is reaped.
        let _ = child.start_kill();
        let _ = tokio::time::timeout(REAP, child.wait()).await;
    }
    // Nobody may be waiting any more.
    let _ = tell.send(ended);
}

/// What `child` printed, once its stdout is at its end and it ended well.
/// Its own end is not enough: while another process holds the pipe open,
/// there may be more to come, and a part of a password is never given.
async fn to_end(child: &mut Child, most: usize) -> Result<Vec<u8>, Failure> {
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Failure::Start("its output could not be read".into()))?;
    let printed = all_of(stdout, most).await?;
    match child.wait().await {
        Ok(status) if status.success() => Ok(printed),
        Ok(_) => Err(Failure::Refused),
        Err(error) => Err(Failure::Start(error.to_string())),
    }
}

/// All of `stream`, to its end, where that is at most `most` bytes. No more
/// than one byte over it is read.
async fn all_of(stream: impl AsyncRead + Unpin, most: usize) -> Result<Vec<u8>, Failure> {
    let mut printed = Vec::new();
    stream
        .take(most as u64 + 1)
        .read_to_end(&mut printed)
        .await
        .map_err(|_| Failure::Unreadable)?;
    if printed.len() > most {
        return Err(Failure::TooMuch { kb: most / 1024 });
    }
    Ok(printed)
}

/// A stand-in for `op`: a shell script in a folder of its own, which is
/// also its working directory, so it can keep files there.
#[cfg(unix)]
#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    pub(crate) struct Fake {
        dir: tempfile::TempDir,
    }

    impl Fake {
        pub(crate) fn new(script: &str) -> Self {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("op");
            // No other program starts while the file is open to write: it
            // would inherit it, and the script could not be run.
            let _alone = tabletist_db::starting::alone();
            std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            Self { dir }
        }

        pub(crate) fn cli(&self) -> Cli {
            self.within(TIMEOUT)
        }

        pub(crate) fn within(&self, timeout: Duration) -> Cli {
            Cli::at(vec![self.dir.path().join("op")], timeout)
        }

        pub(crate) fn write(&self, name: &str, text: &str) {
            std::fs::write(self.dir.path().join(name), text).unwrap();
        }

        /// What the script wrote to `name`, empty where it wrote nothing.
        pub(crate) fn text(&self, name: &str) -> String {
            std::fs::read_to_string(self.dir.path().join(name)).unwrap_or_default()
        }

        /// The process id a script wrote with `echo $$ > pid`, once it has.
        pub(crate) async fn pid(&self) -> i32 {
            for _ in 0..1000 {
                if let Some(pid) = self.text("pid").strip_suffix('\n') {
                    return pid.parse().unwrap();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("the script did not start");
        }
    }

    /// Waits until `pid` is no process, a zombie included: killed, and
    /// waited for.
    pub(crate) async fn gone(pid: i32) {
        let pid = rustix::process::Pid::from_raw(pid).unwrap();
        for _ in 0..1000 {
            if rustix::process::test_kill_process(pid).is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it still runs, or nobody waited for it");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::onepassword::fixture;

    #[tokio::test]
    async fn a_missing_program_says_so() {
        let dir = tempfile::tempdir().unwrap();
        for programs in [
            Vec::new(),
            vec![dir.path().join("op")],
            // A folder of the name is no program.
            vec![dir.path().to_path_buf()],
        ] {
            let cli = Cli::at(programs, TIMEOUT);
            assert_eq!(cli.read(&fixture()).await, Err(Failure::NotInstalled));
        }
    }

    /// A path that depends on the working directory is never run, though a
    /// file is there: a test runs in its crate's folder.
    #[tokio::test]
    async fn a_relative_path_is_never_run() {
        assert!(std::path::Path::new("Cargo.toml").is_file());
        let cli = Cli::at(vec!["Cargo.toml".into()], TIMEOUT);
        assert_eq!(cli.read(&fixture()).await, Err(Failure::NotInstalled));
    }

    #[test]
    fn a_tests_build_knows_no_installed_program() {
        assert!(Cli::installed().programs.is_empty());
    }

    #[test]
    fn every_trusted_place_is_absolute() {
        let places = trusted();
        assert!(!places.is_empty());
        for place in places {
            assert!(place.is_absolute(), "{}", place.display());
        }
    }

    #[test]
    fn an_override_is_told_by_its_start_in_any_case() {
        for name in ["OP_SESSION_bookshop", "OP_CONNECT_TOKEN", "op_account"] {
            assert!(is_override(OsStr::new(name)), "{name}");
        }
        for name in ["PATH", "OPTIONS", "XOP_ACCOUNT", "OP", ""] {
            assert!(!is_override(OsStr::new(name)), "{name}");
        }
    }

    #[tokio::test]
    async fn a_stream_is_read_whole_or_not_at_all() {
        /// Gives `half`, then fails.
        struct Broken(bool);

        impl AsyncRead for Broken {
            fn poll_read(
                mut self: std::pin::Pin<&mut Self>,
                _: &mut std::task::Context<'_>,
                buffer: &mut tokio::io::ReadBuf<'_>,
            ) -> std::task::Poll<std::io::Result<()>> {
                if std::mem::replace(&mut self.0, true) {
                    return std::task::Poll::Ready(Err(std::io::Error::other("broken")));
                }
                buffer.put_slice(b"half");
                std::task::Poll::Ready(Ok(()))
            }
        }

        assert_eq!(all_of(&b"half"[..], 4).await.unwrap(), b"half");
        assert_eq!(
            all_of(&b"half"[..], 3).await,
            Err(Failure::TooMuch { kb: 0 })
        );
        assert_eq!(
            all_of(Broken(false), SECRET_MAX).await,
            Err(Failure::Unreadable)
        );
    }

    #[cfg(unix)]
    mod unix {
        use super::super::fake::{Fake, gone};
        use super::*;

        #[tokio::test]
        async fn a_read_names_the_account_and_the_reference() {
            let fake = Fake::new("printf '%s\\n' \"$@\" > args; printf s3cret");
            assert_eq!(fake.cli().read(&fixture()).await.unwrap(), "s3cret");
            assert_eq!(
                fake.text("args"),
                "--cache=false\nread\n--no-newline\n--account\nBOOKSHOPBOOKSHOPBOOKSHOP22\n\
                 op://Bookshop/Database/password\n"
            );
        }

        #[tokio::test]
        async fn white_space_is_the_passwords_own() {
            for (printed, password) in [
                ("' s3cret \\n'", " s3cret \n"),
                ("'\\ta\\r\\nb\\n\\n'", "\ta\r\nb\n\n"),
                ("' '", " "),
            ] {
                let fake = Fake::new(&format!("printf {printed}"));
                assert_eq!(fake.cli().read(&fixture()).await.unwrap(), password);
            }
        }

        /// Nothing is kept from one read to the next.
        #[tokio::test]
        async fn a_changed_password_is_the_next_read() {
            let fake = Fake::new("cat secret");
            let cli = fake.cli();
            for password in ["first", "second"] {
                fake.write("secret", password);
                assert_eq!(cli.read(&fixture()).await.unwrap(), password);
            }
        }

        #[tokio::test]
        async fn no_override_reaches_the_program_and_its_stdin_is_empty() {
            let fake = Fake::new("env > env; read line || printf empty");
            let mut cli = fake.cli();
            cli.inherited = [
                "OP_SERVICE_ACCOUNT_TOKEN",
                "OP_CONNECT_HOST",
                "OP_CONNECT_TOKEN",
                "OP_SESSION_bookshop",
                "OP_ACCOUNT",
                "BOOKSHOP_KEPT",
            ]
            .map(|name| (name.into(), "planted".into()))
            .to_vec();
            assert_eq!(cli.read(&fixture()).await.unwrap(), "empty");
            let env = fake.text("env");
            assert!(env.contains("BOOKSHOP_KEPT=planted"), "{env}");
            assert!(!env.lines().any(|line| line.starts_with("OP_")), "{env}");
        }

        /// A failure is told by its kind alone, whatever was printed.
        #[tokio::test]
        async fn a_failure_quotes_nothing_that_was_printed() {
            let fake = Fake::new("echo hunter2; echo 'hunter2 in Bookshop' >&2; exit 1");
            let failure = fake.cli().read(&fixture()).await.unwrap_err();
            assert_eq!(failure, Failure::Refused);
            assert!(!format!("{failure} {failure:?}").contains("hunter2"));
        }

        #[tokio::test]
        async fn what_cannot_be_a_password_is_refused() {
            for (script, failure) in [
                ("true", Failure::Nothing),
                ("printf '\\377'", Failure::NotText),
                ("printf 'a\\000b'", Failure::NotText),
                ("kill -9 $$", Failure::Refused),
            ] {
                let fake = Fake::new(script);
                assert_eq!(fake.cli().read(&fixture()).await, Err(failure), "{script}");
            }
        }

        #[tokio::test]
        async fn a_password_has_a_most_and_a_program_over_it_is_stopped() {
            let fake = Fake::new("head -c 65536 /dev/zero | tr '\\0' a");
            assert_eq!(fake.cli().read(&fixture()).await.unwrap().len(), SECRET_MAX);
            let fake = Fake::new("echo $$ > pid; exec yes hunter2");
            assert_eq!(
                fake.cli().read(&fixture()).await,
                Err(Failure::TooMuch { kb: 64 })
            );
            gone(fake.pid().await).await;
        }

        #[tokio::test]
        async fn a_noisy_stderr_holds_nothing_up() {
            let fake = Fake::new("yes noise | head -n 200000 >&2; printf s3cret");
            assert_eq!(fake.cli().read(&fixture()).await.unwrap(), "s3cret");
        }

        #[tokio::test]
        async fn one_that_takes_too_long_is_killed_and_reaped() {
            let fake = Fake::new("echo $$ > pid; printf half; exec sleep 60");
            let cli = fake.within(Duration::from_secs(1));
            assert_eq!(
                cli.read(&fixture()).await,
                Err(Failure::TimedOut { seconds: 1 })
            );
            gone(fake.pid().await).await;
        }

        /// `op` ended well, but what it left running still holds its stdout:
        /// what came so far may be half a password.
        #[tokio::test]
        async fn output_that_never_ends_is_no_password() {
            let fake = Fake::new("printf half; sleep 60 & echo $! > pid");
            let cli = fake.within(Duration::from_secs(2));
            let read = cli.read(&fixture()).await;
            let holder = rustix::process::Pid::from_raw(fake.pid().await).unwrap();
            let _ = rustix::process::kill_process(holder, rustix::process::Signal::KILL);
            assert_eq!(read, Err(Failure::TimedOut { seconds: 2 }));
        }

        /// The rest of a password may come after `op` itself ended.
        #[tokio::test]
        async fn a_password_is_read_to_its_end_after_the_program_ended() {
            let fake = Fake::new("printf s3c; { sleep 1; printf ret; } &");
            assert_eq!(fake.cli().read(&fixture()).await.unwrap(), "s3cret");
        }

        #[tokio::test]
        async fn one_nobody_waits_for_is_killed_and_reaped() {
            let fake = Fake::new("echo $$ > pid; exec sleep 60");
            let cli = fake.cli();
            let read = tokio::spawn(async move { cli.read(&fixture()).await });
            let pid = fake.pid().await;
            read.abort();
            gone(pid).await;
        }

        #[derive(Debug, PartialEq, serde::Deserialize)]
        struct Vault {
            id: String,
        }

        #[tokio::test]
        async fn json_is_read_into_what_is_asked_for() {
            let fake = Fake::new(
                "printf '%s\\n' \"$@\" > args; printf '[{\"id\":\"v1\",\"secret\":\"hunter2\"}]'",
            );
            let place = fixture();
            let vaults: Vec<Vault> = fake
                .cli()
                .json(Some(&place.account), &["vault", "list"])
                .await
                .unwrap();
            assert_eq!(vaults, [Vault { id: "v1".into() }]);
            assert_eq!(
                fake.text("args"),
                "--cache=false\n--format=json\n--account\nBOOKSHOPBOOKSHOPBOOKSHOP22\nvault\nlist\n"
            );
            let _: Vec<Vault> = fake.cli().json(None, &["account", "list"]).await.unwrap();
            assert!(!fake.text("args").contains("--account"));
        }

        #[tokio::test]
        async fn json_that_is_not_what_was_asked_for_is_not_quoted() {
            for printed in ["hunter2", "", "[{\"id\":7}]", "{\"hunter2\":"] {
                let fake = Fake::new(&format!("printf '%s' '{printed}'"));
                let cli = fake.cli();
                let read = cli.json::<Vec<Vault>>(None, &["vault", "list"]).await;
                let failure = read.unwrap_err();
                assert_eq!(failure, Failure::Unreadable, "{printed}");
                assert!(!failure.to_string().contains("hunter2"));
            }
        }

        #[tokio::test]
        async fn json_has_a_larger_most_than_a_password() {
            let long = |bytes: usize| {
                format!("printf '\"'; head -c {bytes} /dev/zero | tr '\\0' a; printf '\"'")
            };
            let fake = Fake::new(&long(JSON_MAX - 2));
            let text: String = fake.cli().json(None, &["item", "get"]).await.unwrap();
            assert_eq!(text.len(), JSON_MAX - 2);
            let fake = Fake::new(&long(JSON_MAX));
            assert_eq!(
                fake.cli().json::<String>(None, &["item", "get"]).await,
                Err(Failure::TooMuch { kb: 4096 })
            );
        }
    }
}
