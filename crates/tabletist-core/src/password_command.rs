//! The command that prints a connection's password (`password =
//! "command"`), for databases that log in with a token that expires: run
//! on the backend before each new database connection, never on the UI
//! thread, and never cached, so a reconnect after the token expired gets a
//! new one. What it prints goes from here to the connect: it is never
//! logged, kept or shown.
//!
//! The dialog writes the command as one line: [`split`] reads it, and
//! [`join`] writes the words a file holds back as one.

use std::process::Stdio;
use std::time::Duration;

/// How long the command may take before it is stopped.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// The most of the command's stderr a failure says.
const STDERR_CHARS: usize = 200;

/// The most a password may be. A token is a few kilobytes at most: a
/// command that prints more is stopped, and nothing it printed is kept.
pub const STDOUT_MAX: usize = 64 * 1024;

/// The most of the end of the command's stderr kept while it runs, to find
/// its last line in.
const STDERR_KEPT: usize = 4 * 1024;

/// A line with a quote that is not closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unclosed;

/// The words of `line`: split at whitespace, a stretch in `"double"` or
/// `'single'` quotes kept whole, quotes and all spaces in it. A backslash
/// is a letter like any other, so a Windows path reads as it is written.
pub fn split(line: &str) -> Result<Vec<String>, Unclosed> {
    let mut words = Vec::new();
    // `Some` once a word has begun: `""` is a word, and empty.
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    for char in line.chars() {
        match quote {
            Some(open) if char == open => quote = None,
            Some(_) => word.get_or_insert_default().push(char),
            None if char.is_whitespace() => words.extend(word.take()),
            None if char == '"' || char == '\'' => {
                quote = Some(char);
                word.get_or_insert_default();
            }
            None => word.get_or_insert_default().push(char),
        }
    }
    if quote.is_some() {
        return Err(Unclosed);
    }
    words.extend(word);
    Ok(words)
}

/// `words` as one line that [`split`] reads back as them.
pub fn join(words: &[String]) -> String {
    words
        .iter()
        .map(|word| written(word))
        .collect::<Vec<_>>()
        .join(" ")
}

fn written(word: &str) -> String {
    let plain = !word.is_empty()
        && !word
            .chars()
            .any(|char| char.is_whitespace() || char == '"' || char == '\'');
    if plain {
        word.to_owned()
    } else if !word.contains('"') {
        format!("\"{word}\"")
    } else if !word.contains('\'') {
        format!("'{word}'")
    } else {
        // Both quotes: each stretch between double quotes in double
        // quotes, and each double quote in single ones, all one word.
        word.split('"')
            .map(|stretch| format!("\"{stretch}\""))
            .collect::<Vec<_>>()
            .join("'\"'")
    }
}

/// Why the command gave no password. Its words start with "the password
/// command", and none of them is what it printed on stdout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// It has no words.
    NoCommand,
    /// It could not be started: the system's words.
    Start(String),
    /// It ended with a failure, and the last line it wrote to stderr.
    Status {
        code: Option<i32>,
        stderr: Option<String>,
    },
    /// It ran longer than [`TIMEOUT`], and was stopped.
    TimedOut,
    /// It printed nothing.
    Nothing,
    /// It printed more than one line.
    Lines,
    /// What it printed is not UTF-8.
    NotText,
    /// It printed more than [`STDOUT_MAX`] bytes, and was stopped.
    TooMuch,
}

impl Failure {
    /// Why, without what the command wrote to stderr, which may name the
    /// person's account: for an agent.
    pub fn reason(&self) -> String {
        match self {
            Self::NoCommand => "the password command is empty".into(),
            Self::Start(error) => format!("the password command could not start: {error}"),
            Self::Status {
                code: Some(code), ..
            } => {
                format!("the password command ended with exit status {code}")
            }
            Self::Status { code: None, .. } => {
                "the password command was stopped before it ended".into()
            }
            Self::TimedOut => format!(
                "the password command took longer than {} seconds",
                TIMEOUT.as_secs()
            ),
            Self::Nothing => "the password command printed nothing".into(),
            Self::Lines => "the password command printed more than one line".into(),
            Self::NotText => "the password command printed something that is not text".into(),
            Self::TooMuch => format!(
                "the password command printed more than {} KB",
                STDOUT_MAX / 1024
            ),
        }
    }
}

/// Why, with the last line the command wrote to stderr: for the person.
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason())?;
        match self {
            Self::Status {
                stderr: Some(stderr),
                ..
            } => write!(f, ": {stderr}"),
            _ => Ok(()),
        }
    }
}

impl From<Failure> for tabletist_db::Error {
    fn from(failure: Failure) -> Self {
        Self::PasswordCommand(failure.to_string())
    }
}

/// Runs `words` (the program, then its arguments) and gives what it
/// printed: the password.
pub async fn run(words: &[String]) -> Result<String, Failure> {
    run_within(words, TIMEOUT).await
}

/// [`run`], stopped after `timeout`.
pub async fn run_within(words: &[String], timeout: Duration) -> Result<String, Failure> {
    let (program, args) = words.split_first().ok_or(Failure::NoCommand)?;
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Stopped when the time is up: dropped with this function.
        .kill_on_drop(true);
    // No console window flashes up beside the app for a console program.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = command
        .spawn()
        .map_err(|error| Failure::Start(error.to_string()))?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(Failure::Start("its output could not be read".into()));
    };
    // Both streams are read as it runs, each into a bounded buffer: a
    // command that never stops printing cannot fill the app's memory.
    // Each is read on its own, into a buffer that can be looked at before
    // the stream ends.
    let printed = Kept::default();
    let errors = Kept::default();
    let mut read_stdout = Reader(tokio::spawn(head(stdout, STDOUT_MAX, printed.clone())));
    let mut read_stderr = Reader(tokio::spawn(tail(stderr, STDERR_KEPT, errors.clone())));
    let ran = tokio::time::timeout(timeout, async {
        let status = tokio::select! {
            fits = &mut read_stdout.0 => {
                if matches!(fits, Ok(false)) {
                    // Too much: stopped and waited for at once, whatever
                    // still holds its stderr open.
                    let _ = child.start_kill();
                    let _ = child.wait().await;
                    return Err(Failure::TooMuch);
                }
                child.wait().await
            }
            status = child.wait() => {
                // It ended: what it printed is in the pipe by now. A
                // process it left running in the background, holding the
                // pipe open, does not keep the answer waiting.
                let read = tokio::time::timeout(GRACE, &mut read_stdout.0).await;
                if matches!(read, Ok(Ok(false))) {
                    return Err(Failure::TooMuch);
                }
                status
            }
        };
        let status = status.map_err(|error| Failure::Start(error.to_string()))?;
        if !status.success() {
            // Likewise for its last words on stderr.
            let _ = tokio::time::timeout(GRACE, &mut read_stderr.0).await;
            return Err(Failure::Status {
                code: status.code(),
                stderr: last_line(&errors.taken()),
            });
        }
        password_of(printed.taken())
    })
    .await;
    // Neither reader reads on for a process left in the background: each
    // stops as it is dropped here, or wherever the run is dropped.
    ran.unwrap_or(Err(Failure::TimedOut))
}

/// A task that reads one of the command's streams, stopped when it is
/// dropped: the run's end, however it ends. A run dropped half way (a Test
/// stopped) leaves no reader on a pipe a background process holds open.
struct Reader<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for Reader<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// How long what the command wrote may take to arrive once it ended.
const GRACE: Duration = Duration::from_millis(500);

/// What a stream gave so far, shared with the task that reads it.
#[derive(Clone, Default)]
struct Kept(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl Kept {
    fn with<T>(&self, change: impl FnOnce(&mut Vec<u8>) -> T) -> T {
        change(
            &mut self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// What it holds, taken out.
    fn taken(&self) -> Vec<u8> {
        self.with(std::mem::take)
    }
}

/// The password in what the command printed: one line, less one line
/// ending at its end. A blank line after it is a second line.
fn password_of(printed: Vec<u8>) -> Result<String, Failure> {
    let printed = String::from_utf8(printed).map_err(|_| Failure::NotText)?;
    let line = match printed.strip_suffix('\n') {
        Some(line) => line.strip_suffix('\r').unwrap_or(line),
        None => &printed,
    };
    if line.is_empty() {
        return Err(Failure::Nothing);
    }
    if line.contains(['\n', '\r']) {
        return Err(Failure::Lines);
    }
    Ok(line.to_owned())
}

/// Reads `stream` into `kept` to its end: `false`, and no more is read,
/// once it is longer than `most` bytes.
async fn head(mut stream: impl tokio::io::AsyncRead + Unpin, most: usize, kept: Kept) -> bool {
    use tokio::io::AsyncReadExt as _;
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return true,
            Ok(read) => {
                let fits = kept.with(|kept| {
                    let fits = kept.len() + read <= most;
                    if fits {
                        kept.extend_from_slice(&chunk[..read]);
                    } else {
                        kept.clear();
                    }
                    fits
                });
                if !fits {
                    return false;
                }
            }
        }
    }
}

/// Reads `stream` to its end, keeping its last `most` bytes in `kept`.
async fn tail(mut stream: impl tokio::io::AsyncRead + Unpin, most: usize, kept: Kept) {
    use tokio::io::AsyncReadExt as _;
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(read) => kept.with(|kept| {
                kept.extend_from_slice(&chunk[..read]);
                let over = kept.len().saturating_sub(most);
                kept.drain(..over);
            }),
        }
    }
}

/// The last line of `stderr` with anything in it, trimmed, at most
/// [`STDERR_CHARS`] characters.
fn last_line(stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    let line = text.lines().map(str::trim).rfind(|line| !line.is_empty())?;
    let mut cut: String = line.chars().take(STDERR_CHARS).collect();
    if line.chars().count() > STDERR_CHARS {
        cut.push('…');
    }
    Some(cut)
}

/// Fills the password of `secrets` from `command`, where there is one.
pub async fn fill(
    secrets: &mut tabletist_db::Secrets,
    command: Option<&[String]>,
) -> Result<(), tabletist_db::Error> {
    if let Some(command) = command {
        secrets.password = Some(run(command).await?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        split(line).unwrap()
    }

    #[test]
    fn a_line_splits_at_spaces_and_keeps_quoted_spaces() {
        assert_eq!(
            words("gcloud sql  generate-login-token"),
            ["gcloud", "sql", "generate-login-token"]
        );
        assert_eq!(
            words(r#""/Applications/My Tools/token" --profile 'prod one' """#),
            ["/Applications/My Tools/token", "--profile", "prod one", ""]
        );
        assert_eq!(
            words(r"C:\tools\gcloud.cmd sql"),
            [r"C:\tools\gcloud.cmd", "sql"]
        );
        assert_eq!(words(r#"a"b c"d"#), ["ab cd"]);
        assert_eq!(words("   "), Vec::<String>::new());
        assert_eq!(split("aws 'rds"), Err(Unclosed));
    }

    #[test]
    fn joined_words_split_back_as_they_were() {
        let cases: &[&[&str]] = &[
            &["gcloud", "sql", "generate-login-token"],
            &["/Applications/My Tools/token", "--name", "it's"],
            &["say", "\"hi\"", "", "both ' and \" here", "\"", "'"],
            &[r"C:\Program Files\x\token.cmd", "tab\there"],
        ];
        for case in cases {
            let case: Vec<String> = case.iter().map(|word| (*word).to_owned()).collect();
            assert_eq!(split(&join(&case)).unwrap(), case, "{}", join(&case));
        }
        assert_eq!(
            join(&["gcloud".into(), "sql".into()]),
            "gcloud sql",
            "plain words are written plainly"
        );
    }

    #[test]
    fn a_failure_says_why_and_the_reason_leaves_stderr_out() {
        let failure = Failure::Status {
            code: Some(1),
            stderr: Some("ERROR: no active account".into()),
        };
        assert_eq!(
            failure.to_string(),
            "the password command ended with exit status 1: ERROR: no active account"
        );
        assert_eq!(
            failure.reason(),
            "the password command ended with exit status 1"
        );
        assert_eq!(
            tabletist_db::Error::from(Failure::TimedOut).to_string(),
            "the password command took longer than 30 seconds"
        );
    }

    #[test]
    fn stderr_gives_its_last_line_cut_short() {
        assert_eq!(
            last_line(b"Updating...\nERROR: expired\n\n"),
            Some("ERROR: expired".into())
        );
        assert_eq!(last_line(b"\n  \n"), None);
        let long = "x".repeat(300);
        let cut = last_line(long.as_bytes()).unwrap();
        assert_eq!(cut.chars().count(), STDERR_CHARS + 1);
        assert!(cut.ends_with('…'));
    }

    #[tokio::test]
    async fn an_empty_command_runs_nothing() {
        assert_eq!(run(&[]).await, Err(Failure::NoCommand));
    }

    #[tokio::test]
    async fn a_program_that_is_not_there_cannot_start() {
        let missing = vec!["tabletist-no-such-program-420".to_owned()];
        assert!(matches!(run(&missing).await, Err(Failure::Start(_))));
    }

    #[cfg(unix)]
    mod unix {
        use super::super::*;

        fn sh(script: &str) -> Vec<String> {
            vec!["sh".into(), "-c".into(), script.into()]
        }

        #[tokio::test]
        async fn what_it_prints_is_the_password_less_its_line_ending() {
            assert_eq!(run(&sh("printf 'tok3n\\r\\n'")).await.unwrap(), "tok3n");
            assert_eq!(run(&sh("echo ' spaced '")).await.unwrap(), " spaced ");
        }

        #[tokio::test]
        async fn stdin_is_empty() {
            assert_eq!(run(&sh("read line || echo empty")).await.unwrap(), "empty");
        }

        #[tokio::test]
        async fn a_failing_command_says_its_status_and_last_stderr_line() {
            let failed = run(&sh(
                "echo secret-token; echo 'first' >&2; echo 'ERROR: log in' >&2; exit 3",
            ))
            .await
            .unwrap_err();
            assert_eq!(
                failed,
                Failure::Status {
                    code: Some(3),
                    stderr: Some("ERROR: log in".into())
                }
            );
            assert!(!failed.to_string().contains("secret-token"));
        }

        #[tokio::test]
        async fn printing_nothing_or_two_lines_gives_no_password() {
            assert_eq!(run(&sh("true")).await, Err(Failure::Nothing));
            assert_eq!(run(&sh("printf '\\n'")).await, Err(Failure::Nothing));
            assert_eq!(run(&sh("printf 'a\\nb\\n'")).await, Err(Failure::Lines));
            assert_eq!(
                run(&sh("printf 'token\\n\\n'")).await,
                Err(Failure::Lines),
                "a blank line after it is a second line"
            );
            assert_eq!(run(&sh("printf 'token\\r'")).await, Err(Failure::Lines));
            assert_eq!(run(&sh("printf '\\377'")).await, Err(Failure::NotText));
        }

        #[tokio::test]
        async fn a_command_that_never_stops_printing_is_stopped() {
            let started = std::time::Instant::now();
            assert_eq!(run(&sh("yes")).await, Err(Failure::TooMuch));
            // Stopped at once, not at the timeout.
            assert!(started.elapsed() < Duration::from_secs(10));
            // Its stderr is read to the end, its last line kept.
            let noisy = run(&sh(
                "yes noise | head -n 200000 >&2; echo 'ERROR: last' >&2; exit 4",
            ))
            .await
            .unwrap_err();
            assert_eq!(
                noisy,
                Failure::Status {
                    code: Some(4),
                    stderr: Some("ERROR: last".into())
                }
            );
            // Stopped as soon as stdout is too much, though its stderr
            // stays open.
            let started = std::time::Instant::now();
            assert_eq!(
                run(&sh("yes | head -c 65537; exec sleep 20")).await,
                Err(Failure::TooMuch)
            );
            assert!(started.elapsed() < Duration::from_secs(10));
            // A long token is not too much.
            let token = "t".repeat(STDOUT_MAX - 1);
            assert_eq!(run(&sh(&format!("echo {token}"))).await.unwrap(), token);
        }

        /// A reader stops as it is dropped, as a run dropped half way
        /// drops it.
        #[tokio::test]
        async fn a_reader_stops_when_it_is_dropped() {
            let reader = Reader(tokio::spawn(std::future::pending::<()>()));
            let task = reader.0.abort_handle();
            drop(reader);
            let stopped = tokio::time::timeout(Duration::from_secs(5), async {
                while !task.is_finished() {
                    tokio::task::yield_now().await;
                }
            })
            .await;
            assert!(stopped.is_ok(), "the reader still runs");
        }

        /// A process the command leaves running in the background, with
        /// its output still open, does not hold up the answer: the
        /// command's own end does.
        #[tokio::test]
        async fn a_process_left_in_the_background_does_not_hold_the_answer() {
            let started = std::time::Instant::now();
            assert_eq!(
                run(&sh("echo t0ken; sleep 10 & exit 0")).await.unwrap(),
                "t0ken"
            );
            assert_eq!(
                run(&sh("echo 'ERROR: log in' >&2; sleep 10 & exit 1")).await,
                Err(Failure::Status {
                    code: Some(1),
                    stderr: Some("ERROR: log in".into())
                })
            );
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "{:?}",
                started.elapsed()
            );
        }

        #[tokio::test]
        async fn a_command_that_takes_too_long_is_stopped() {
            let started = std::time::Instant::now();
            let slow = run_within(&sh("sleep 20; echo late"), Duration::from_millis(200)).await;
            assert_eq!(slow, Err(Failure::TimedOut));
            assert!(started.elapsed() < Duration::from_secs(10));
        }

        #[tokio::test]
        async fn fill_puts_the_password_in_place() {
            let mut secrets = tabletist_db::Secrets::default();
            fill(&mut secrets, None).await.unwrap();
            assert_eq!(secrets.password, None);
            fill(&mut secrets, Some(&sh("echo t0ken"))).await.unwrap();
            assert_eq!(secrets.password.as_deref(), Some("t0ken"));
            let failed = fill(&mut secrets, Some(&sh("exit 1"))).await.unwrap_err();
            assert!(matches!(failed, tabletist_db::Error::PasswordCommand(_)));
        }
    }
}
