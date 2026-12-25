//! How the command line and `tabletist mcp` reach the running app: a
//! socket in a directory private to the user (`AppDirs::agents_dir`), or
//! on Windows a named pipe whose name is written there, and a key beside
//! it that each side proves it holds. [`reach`] is the caller's side.
//!
//! The caller sends one line, a [`Hello`] with a challenge. The app
//! answers with its proof that it holds the key, and a challenge of its
//! own ([`Answer::Prove`]); the caller checks it before it says anything
//! else, and sends its own proof ([`Reply`]), with the protocol that
//! follows ([`Client`]); the app answers [`Answer::Ok`] for MCP or
//! [`Answer::Cli`] for the command line. Neither sends the key, so what
//! does not hold it learns nothing: not the key from a caller that reached
//! something else at the endpoint, which on Windows another account can
//! make once the app's pipe is gone, nor a request. After that the bytes
//! are the protocol's: the command line's one request and answer, or an
//! MCP session that the relay copies and understands none of.
//!
//! The files keep the names they had when MCP was the only way in
//! (`mcp.sock`, `mcp.key`, `mcp.lock`, `mcp.pipe`, the pipe's
//! `tabletist-mcp-` prefix): a command line or relay of another version
//! finds them there.

pub mod reach;

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt};

/// Whether agents can reach the app on this system: through a socket on
/// Linux and macOS, a named pipe on Windows.
pub const AVAILABLE: bool = cfg!(any(unix, windows));

/// What the agent is told when the app is not there to reach, or stops as
/// the relay says its line.
pub const NOT_RUNNING: &str = "Tabletist is not running, or agents are off in it. Open Tabletist, turn agents on, then reconnect.";

/// What the app says to a first line it cannot read.
pub const UNREAD: &str = "Tabletist could not read what the relay sent.";

/// What a refusal before the app has proved the key may say: the app's
/// own sentences for it. Any other text came from what does not hold the
/// key, and does not reach the agent.
pub fn refused_before_proof(said: String) -> String {
    match [NOT_RUNNING, UNREAD].contains(&said.as_str()) {
        true => said,
        false => NOT_PROVEN.to_owned(),
    }
}

/// What the agent is told when the app's pipe is there and stays busy, on
/// Windows: as many connections as the app greets at once are waiting to
/// prove the key, and a pipe has no queue for the next.
pub const BUSY: &str = "Tabletist is busy with other connections to it. Try again in a moment.";

/// What the agent is told when what answered at the endpoint could not
/// prove it holds the key: not this Tabletist, or a key file that changed
/// since. It was told nothing.
pub const NOT_PROVEN: &str = "What answered at Tabletist's endpoint did not prove it holds Tabletist's key, and was told nothing. Open Tabletist, then start the agent's MCP server again.";

/// Why a server does not start where another Tabletist serves agents
/// already: the person is told it after the app's own words.
pub const ANOTHER_SERVES: &str = "another Tabletist is serving agents already";

/// The socket's name in the directory.
pub const SOCKET: &str = "mcp.sock";

/// The name of the file a server holds locked while it listens in the
/// directory: a second one that finds it locked stops before it touches
/// the socket or the key. It is never removed: a lock is on the file, and
/// a start that removed it would lock one another start no longer sees.
pub const LOCK: &str = "mcp.lock";

/// The key's name in the directory: new each time the server starts.
pub const KEY: &str = "mcp.key";

/// On Windows, the name of the file in the directory that holds the pipe's
/// name, which is new each time the server starts: no other account can
/// know it before the server makes the pipe, and so none can make one of
/// that name first and be sent the key.
pub const PIPE: &str = "mcp.pipe";

/// How every pipe's name starts. The rest is [`new_pipe`]'s hex.
pub const PIPE_PREFIX: &str = r"\\.\pipe\tabletist-mcp-";

/// The names of one endpoint's files in the directory: the one programs
/// reach ([`DATA`]), or the service's own ([`crate::control::NAMES`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Names {
    /// The socket, on Linux and macOS.
    pub socket: &'static str,
    /// The key each side proves it holds.
    pub key: &'static str,
    /// The file that holds the pipe's name, on Windows.
    pub pipe: &'static str,
    /// How the pipe's name starts.
    pub prefix: &'static str,
}

/// The endpoint programs reach.
pub const DATA: Names = Names {
    socket: SOCKET,
    key: KEY,
    pipe: PIPE,
    prefix: PIPE_PREFIX,
};

impl Names {
    /// A new name for this endpoint's pipe.
    pub fn new_pipe(&self) -> String {
        format!("{}{}", self.prefix, uuid::Uuid::new_v4().simple())
    }

    /// Whether `name`, as read from its file, is one [`Self::new_pipe`]
    /// makes: a pipe on this computer, never a path to another one's.
    pub fn is_pipe(&self, name: &str) -> bool {
        name.strip_prefix(self.prefix)
            .is_some_and(|rest| rest.len() == 32 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
    }
}

/// The longest path of a socket macOS takes (its `sun_path` holds 104
/// bytes, the last of them the end of the string).
pub const MAX_SOCKET_PATH: usize = 103;

/// The longest line of a [`Hello`] or an [`Answer`]: a working directory
/// fits many times over.
pub const MAX_LINE: usize = 16 * 1024;

/// How long either side waits for the other's line.
pub const LINE_TIME: Duration = Duration::from_secs(5);

/// What the relay says first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The relay's version, for the app's log.
    pub version: String,
    /// What the app proves it holds the key with ([`new_nonce`]).
    pub challenge: String,
}

/// What the app answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// The app holds the key: `proof` is [`prove`]'s for the relay's
    /// challenge, from the app's [`Side`]. The relay proves it holds the
    /// key too, for `challenge`.
    Prove { proof: String, challenge: String },
    /// The session begins with the next byte.
    Ok,
    /// To a command line ([`Client::Cli`]): the session begins with the
    /// next byte, and speaks `protocol` (`tabletist_access::wire::PROTOCOL`)
    /// at `revision` (`wire::REVISION`), which an app that said none
    /// answers at 1. An app older than the command line answers
    /// [`Answer::Ok`] instead.
    Cli {
        protocol: u32,
        #[serde(default = "first_revision")]
        revision: u32,
        /// What it reads beside its revision
        /// (`tabletist_access::wire::TRACKED_CALLS`). An app from before
        /// there were any says none, and a command line from before
        /// ignores them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        features: Vec<String>,
    },
    /// It does not, and why, for the person: the relay passes it on to the
    /// agent.
    Refused(String),
}

/// The revision of an app that names none.
fn first_revision() -> u32 {
    1
}

/// The relay's proof that it holds the key, for the app's challenge, and
/// what it tells only an app that has proved it holds the key too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub proof: String,
    /// The directory the agent started the relay in: its last part names
    /// the session's project for the person.
    pub cwd: Option<String>,
    /// Which protocol follows. Left out, as `tabletist mcp` and every relay
    /// before the command line leave it, it is MCP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<Client>,
    /// The revision of the command line's protocol it speaks
    /// (`tabletist_access::wire::REVISION`). Left out, as every relay and
    /// command line before revision 3 leave it, it is 1: a session that
    /// is told of no connection that offers only published queries, and
    /// may ask for none. An older app ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u32>,
}

/// What speaks once the greeting is over. It says which protocol the
/// session is, not who is at the other end: anything that holds the key
/// may speak either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Client {
    /// An agent's MCP client, through `tabletist mcp`.
    Mcp,
    /// A command of `tabletist`'s own (`tabletist query`): one request of
    /// `tabletist_access::wire`, one answer.
    Cli,
}

/// Who proves: each side's proof is its own, so neither can hand back the
/// other's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    App,
    Relay,
}

/// A new challenge: 122 random bits, as hex.
pub fn new_nonce() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// The proof that `side` holds `key`, for `challenge`: an HMAC-SHA-256 of
/// the side's name and the challenge under the key, as hex.
pub fn prove(key: &str, side: Side, challenge: &str) -> String {
    use hmac::{KeyInit, Mac};
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes())
        .expect("HMAC takes a key of any length");
    let name: &[u8] = match side {
        Side::App => b"tabletist app\n",
        Side::Relay => b"tabletist relay\n",
    };
    mac.update(name);
    mac.update(challenge.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A key: 244 random bits, as two version 4 UUIDs' worth of hex.
pub fn new_key() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// A new name for the server's pipe.
pub fn new_pipe() -> String {
    DATA.new_pipe()
}

/// Whether `name`, as read from [`PIPE`], is a name [`new_pipe`] makes: a
/// pipe on this computer, never a path to another one's.
pub fn is_pipe(name: &str) -> bool {
    DATA.is_pipe(name)
}

/// Whether `given` is `key`, in a time that does not tell how much of it
/// was right.
pub fn same_key(given: &str, key: &str) -> bool {
    let (given, key) = (given.as_bytes(), key.as_bytes());
    given.len() == key.len()
        && given
            .iter()
            .zip(key)
            .fold(0u8, |differ, (a, b)| differ | (a ^ b))
            == 0
}

/// The name of a session's project: shared with the standalone command
/// line, which labels its audit entries the same way.
pub use tabletist_access::project;

/// Reads one line of at most `max` bytes, a byte at a time: nothing past
/// its end is taken from `from`, which then carries the session. `None` at
/// the end of the stream before any byte, and an error for a line too long
/// or cut short.
pub async fn read_line<R: AsyncRead + Unpin>(
    from: &mut R,
    max: usize,
) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let mut byte = [0u8; 1];
        if from.read(&mut byte).await? == 0 {
            return match line.is_empty() {
                true => Ok(None),
                false => Err(std::io::ErrorKind::UnexpectedEof.into()),
            };
        }
        if byte[0] == b'\n' {
            return Ok(Some(line));
        }
        if line.len() == max {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "the line is too long",
            ));
        }
        line.push(byte[0]);
    }
}

/// The command line as a person or an agent starts it: how a shell names
/// it, and the file that runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    /// `tabletist` where the program a shell finds by that name is this
    /// one; else this one's whole path, quoted as this system's shell
    /// reads it back.
    pub word: String,
    /// The file Settings' Test command line runs: the one `word` names.
    pub run: std::path::PathBuf,
}

static COMMAND_LINE: std::sync::OnceLock<CommandLine> = std::sync::OnceLock::new();

/// [`command_line`] where it is worked out already: what the UI reads.
pub fn command_line_ready() -> Option<&'static CommandLine> {
    COMMAND_LINE.get()
}

/// How this Tabletist's command line is started, worked out once by
/// looking at the disk: on the backend's runtime as it starts
/// (`Backend::start_with`), never on the UI thread, which asks
/// [`command_line_ready`].
///
/// This program is the command line, but for where it cannot be started
/// as one: an AppImage's program is in a mount that goes with the app, so
/// the AppImage itself (`$APPIMAGE`) is named; on Windows the windowed
/// `tabletist.exe` writes to no console, so `tabletist.com` beside it is.
/// A package's program on the `PATH` is `tabletist`.
pub fn command_line() -> &'static CommandLine {
    COMMAND_LINE.get_or_init(|| {
        let exe = std::env::current_exe().ok();
        let appimage = std::env::var_os("APPIMAGE")
            .map(std::path::PathBuf::from)
            .filter(|file| cfg!(target_os = "linux") && file.is_file());
        let console = exe
            .as_deref()
            .map(|exe| exe.with_file_name("tabletist.com"))
            .filter(|file| cfg!(windows) && file.is_file());
        let on_path = std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path).find_map(|dir| {
                EXES.iter()
                    .map(|name| dir.join(name))
                    .find(|file| file.is_file())
            })
        });
        command_line_for(
            exe.as_deref(),
            appimage.or(console).as_deref(),
            on_path.as_deref(),
        )
    })
}

/// The program's file names on the `PATH`, in the order a shell tries
/// them: on Windows the console program first, as `PATHEXT` has it.
const EXES: &[&str] = if cfg!(windows) {
    &["tabletist.com", "tabletist.exe"]
} else {
    &["tabletist"]
};

/// The command line of `exe`, this program, whose command line is
/// `instead` where it has another (an AppImage, or Windows' console
/// program); `on_path` is the program a shell finds as `tabletist`.
fn command_line_for(
    exe: Option<&std::path::Path>,
    instead: Option<&std::path::Path>,
    on_path: Option<&std::path::Path>,
) -> CommandLine {
    use std::path::Path;
    let same = |a: &Path, b: &Path| match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    let file = instead.or(exe);
    // The one on the PATH is this one where it is either file: Windows'
    // finds the console program first, an AppImage's link the AppImage.
    let ours = |found: &Path| {
        [exe, instead]
            .into_iter()
            .flatten()
            .any(|ours| same(ours, found))
    };
    match (file, on_path) {
        (Some(_), Some(found)) if ours(found) => CommandLine {
            word: "tabletist".to_owned(),
            run: found.to_path_buf(),
        },
        (Some(file), _) => CommandLine {
            word: shell_word(&file.to_string_lossy()),
            run: file.to_path_buf(),
        },
        (None, found) => CommandLine {
            word: "tabletist".to_owned(),
            run: found.map_or_else(|| EXES[0].into(), Path::to_path_buf),
        },
    }
}

/// `word` as this system's shell reads it back: a POSIX shell's, or on
/// Windows the Command Prompt's and PowerShell's.
fn shell_word(word: &str) -> String {
    if cfg!(windows) {
        windows_word(word)
    } else {
        posix_word(word)
    }
}

/// Whether `word` is not empty and is made of letters, digits and
/// `others` alone.
fn plain_word(word: &str, others: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || others.contains(c))
}

/// `word` as a POSIX shell reads it back: as it is when nothing in it is
/// special, else in single quotes.
fn posix_word(word: &str) -> String {
    match plain_word(word, "/._-+:@%,=") {
        true => word.to_owned(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    }
}

/// `word` as the Command Prompt and PowerShell read it back, as an
/// argument, as it is in Claude Code's command: as it is when it is made
/// of what neither reads as anything else, else in double quotes, which
/// keep a space, a comma, a bracket and an apostrophe as they are. A path
/// on Windows holds no double quote. In double quotes PowerShell still
/// expands `$` and a backtick, and the Command Prompt `%NAME%`: a path that
/// holds them is not quoted against that, and an installed Tabletist's
/// holds none. A line that starts with a quoted program runs it in the
/// Command Prompt, and in PowerShell only after `&`: the command for other
/// agents is what an agent starts, not a line for a shell.
fn windows_word(word: &str) -> String {
    match plain_word(word, "\\/._-:") {
        true => word.to_owned(),
        false => format!("\"{word}\""),
    }
}

/// `argument` (a connection's name, say) as this system's shells read it
/// back as one argument, or None where none can be written that every
/// shell reads back: see [`quote_argument`].
pub fn shell_argument(argument: &str) -> Option<String> {
    quote_argument(argument, cfg!(windows))
}

/// `argument` as a shell reads it back as one argument. On Unix as it is
/// when nothing in it is special, else in single quotes, inside which no
/// shell expands `$`, a backtick or `!`: always. On Windows in double
/// quotes, which the Command Prompt and PowerShell both take, but inside
/// which PowerShell expands `$` and a backtick, the Command Prompt `%`, and
/// a program reads `\"` as a quote: a name holding any of those, or `"`
/// itself, or ending in `\`, is None, and the caller shows a placeholder.
pub fn quote_argument(argument: &str, windows: bool) -> Option<String> {
    match windows {
        true if plain_word(argument, "\\/._-:") => Some(argument.to_owned()),
        true if argument.contains(['$', '`', '%', '"']) || argument.ends_with('\\') => None,
        true => Some(format!("\"{argument}\"")),
        false => Some(posix_word(argument)),
    }
}

/// `value` as one line of JSON, with its end.
pub fn line_of<T: Serialize>(value: &T) -> Vec<u8> {
    let mut line = serde_json::to_vec(value).unwrap_or_default();
    line.push(b'\n');
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_long_new_each_time_and_compared_whole() {
        let key = new_key();
        assert_eq!(key.len(), 64);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()), "{key}");
        assert_ne!(key, new_key());
        assert!(same_key(&key, &key));
        assert!(!same_key(&key[..63], &key));
        assert!(!same_key(&format!("{key}0"), &key));
        let mut other = key.clone().into_bytes();
        other[63] = if other[63] == b'0' { b'1' } else { b'0' };
        assert!(!same_key(&String::from_utf8(other).unwrap(), &key));
        assert!(!same_key("", &key));
    }

    /// An app of the first revision says no revision; one of this says
    /// its own, which an older command line ignores.
    #[test]
    fn an_answer_without_a_revision_is_the_first() {
        let old: Answer = serde_json::from_str(r#"{"cli":{"protocol":1}}"#).unwrap();
        assert_eq!(
            old,
            Answer::Cli {
                protocol: 1,
                revision: 1,
                features: Vec::new(),
            }
        );
        let new = serde_json::to_string(&Answer::Cli {
            protocol: 1,
            revision: 2,
            features: Vec::new(),
        })
        .unwrap();
        assert_eq!(new, r#"{"cli":{"protocol":1,"revision":2}}"#);
    }

    /// What a command line from before the features reads an answer as,
    /// its type as it was then.
    #[test]
    fn an_older_command_line_reads_an_answer_with_features() {
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Older {
            Cli {
                protocol: u32,
                #[serde(default = "first_revision")]
                revision: u32,
            },
        }
        let line = line_of(&Answer::Cli {
            protocol: 1,
            revision: 4,
            features: vec!["tracked_calls".into()],
        });
        assert_eq!(
            serde_json::from_slice::<Older>(&line).unwrap(),
            Older::Cli {
                protocol: 1,
                revision: 4
            }
        );
    }

    #[test]
    fn a_project_is_the_last_part_of_the_directory_and_nothing_odd() {
        assert_eq!(
            project("/home/ada/src/bookshop").as_deref(),
            Some("bookshop")
        );
        assert_eq!(project("/").as_deref(), None);
        assert_eq!(project("").as_deref(), None);
        assert_eq!(
            project("/home/ada/book\u{1b}[2Jshop").as_deref(),
            Some("book[2Jshop")
        );
        assert_eq!(
            project(&format!("/x/{}", "a".repeat(100))).unwrap().len(),
            64
        );
        assert_eq!(
            project("/home/ada/repo\u{202e}gnp.exe\u{200b}").as_deref(),
            Some("repognp.exe")
        );
    }

    #[test]
    fn the_lines_are_json_and_an_answer_names_its_kind() {
        let hello = Hello {
            version: "1.0.0".into(),
            challenge: new_nonce(),
        };
        let line = line_of(&hello);
        assert!(line.ends_with(b"\n"));
        assert_eq!(
            serde_json::from_slice::<Hello>(&line[..line.len() - 1]).unwrap(),
            hello
        );
        assert_eq!(line_of(&Answer::Ok), b"\"ok\"\n");
        assert_eq!(
            line_of(&Answer::Refused("no".into())),
            b"{\"refused\":\"no\"}\n"
        );
        assert_eq!(
            line_of(&Answer::Prove {
                proof: "p".into(),
                challenge: "c".into()
            }),
            b"{\"prove\":{\"proof\":\"p\",\"challenge\":\"c\"}}\n"
        );
        // A newer relay may say more: what this one does not know is
        // passed over.
        let newer: Reply =
            serde_json::from_str(r#"{"proof":"p","cwd":null,"shell":"zsh"}"#).unwrap();
        assert_eq!(newer.cwd, None);
    }

    #[test]
    fn a_proof_is_the_keys_and_the_sides_and_the_challenges() {
        let key = new_key();
        let challenge = new_nonce();
        let proof = prove(&key, Side::App, &challenge);
        // HMAC-SHA-256, as hex.
        assert_eq!(proof.len(), 64);
        assert!(proof.bytes().all(|b| b.is_ascii_hexdigit()), "{proof}");
        assert_eq!(prove(&key, Side::App, &challenge), proof);
        // Another key, another side or another challenge: another proof.
        // The app's cannot be handed back as the relay's.
        assert_ne!(prove(&new_key(), Side::App, &challenge), proof);
        assert_ne!(prove(&key, Side::Relay, &challenge), proof);
        assert_ne!(prove(&key, Side::App, &new_nonce()), proof);
        // RFC 4231's second case, under the app's side's name: the HMAC is
        // the standard one.
        use hmac::{KeyInit, Mac};
        let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(b"Jefe").unwrap();
        mac.update(b"what do ya want for nothing?");
        let standard: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            standard,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn a_name_is_quoted_as_each_shell_reads_it_back_or_not_at_all() {
        // Unix: single quotes, in which nothing is expanded.
        for (name, quoted) in [
            ("Bookshop", "Bookshop"),
            ("Bookshop · dev", "'Bookshop · dev'"),
            ("Prod $USER", "'Prod $USER'"),
            ("a`id`b!", "'a`id`b!'"),
            ("Ada's", r"'Ada'\''s'"),
        ] {
            assert_eq!(
                quote_argument(name, false).as_deref(),
                Some(quoted),
                "{name}"
            );
        }
        // Windows: double quotes where both shells keep the name as it is.
        assert_eq!(
            quote_argument("Bookshop · dev", true).as_deref(),
            Some("\"Bookshop · dev\"")
        );
        assert_eq!(
            quote_argument("Bookshop", true).as_deref(),
            Some("Bookshop")
        );
        // And none where PowerShell, the Command Prompt or a program's
        // reading of its arguments would change it.
        for name in [
            "Prod $env:USERNAME",
            "Sales %USERPROFILE%",
            "a`b c",
            "say \"hi\"",
            "C:\\Data dir\\",
        ] {
            assert_eq!(quote_argument(name, true), None, "{name}");
        }
    }

    #[test]
    fn the_command_line_is_this_program_and_quotes_its_path_where_it_must() {
        use std::path::Path;
        let word = |exe: Option<&str>, instead: Option<&str>, on_path: Option<&str>| {
            command_line_for(
                exe.map(Path::new),
                instead.map(Path::new),
                on_path.map(Path::new),
            )
            .word
        };
        let exe = "/usr/bin/tabletist";
        assert_eq!(word(Some(exe), None, Some(exe)), "tabletist");
        // Another tabletist on the PATH, or none: this one, by its path.
        assert_eq!(word(Some(exe), None, Some("/opt/old/tabletist")), exe);
        assert_eq!(word(Some(exe), None, None), exe);
        let bundle = "/Applications/Tabletist.app/Contents/MacOS/tabletist";
        assert_eq!(word(Some(bundle), None, None), bundle);
        // Quoted where it must be, as this system's shell reads it.
        let spaced = "/Users/ada/My Apps/Tabletist's/tabletist";
        assert_eq!(word(Some(spaced), None, None), shell_word(spaced));
        // An AppImage is named, never the mount it runs from; and one
        // on the PATH is the command line.
        let mount = "/tmp/.mount_TabletXYZ/usr/bin/tabletist";
        let image = "/home/ada/Apps/Tabletist.AppImage";
        let line = command_line_for(Some(Path::new(mount)), Some(Path::new(image)), None);
        assert_eq!(line.word, image);
        assert_eq!(line.run, Path::new(image));
        assert_eq!(word(Some(mount), Some(image), Some(image)), "tabletist");
        // Windows: the console program beside the windowed one.
        let windowed = r"C:\Program Files\Tabletist\tabletist.exe";
        let console = r"C:\Program Files\Tabletist\tabletist.com";
        let line = command_line_for(Some(Path::new(windowed)), Some(Path::new(console)), None);
        assert_eq!(line.word, shell_word(console));
        assert_eq!(line.run, Path::new(console));
        assert_eq!(
            word(Some(windowed), Some(console), Some(console)),
            "tabletist"
        );
        // Not known at all: the name.
        assert_eq!(word(None, None, None), "tabletist");
    }

    #[test]
    fn a_path_is_quoted_as_each_kind_of_shell_reads_it() {
        assert_eq!(posix_word("/usr/bin/tabletist"), "/usr/bin/tabletist");
        assert_eq!(
            posix_word("/Users/ada/My Apps/Tabletist's/tabletist"),
            "'/Users/ada/My Apps/Tabletist'\\''s/tabletist'"
        );
        // A backslash is a POSIX shell's own.
        assert_eq!(posix_word(r"a\b"), r"'a\b'");
        assert_eq!(
            windows_word(r"C:\Tools\tabletist.exe"),
            r"C:\Tools\tabletist.exe"
        );
        assert_eq!(
            windows_word(r"C:\Users\Ada Lovelace\AppData\Local\Programs\Tabletist\tabletist.exe"),
            r#""C:\Users\Ada Lovelace\AppData\Local\Programs\Tabletist\tabletist.exe""#
        );
        // A comma, which PowerShell reads as a list, and brackets.
        assert_eq!(windows_word(r"C:\a,b\t.exe"), r#""C:\a,b\t.exe""#);
        assert_eq!(
            windows_word(r"C:\Program Files (x86)\t.exe"),
            r#""C:\Program Files (x86)\t.exe""#
        );
    }

    #[test]
    fn a_pipes_name_is_new_each_time_and_one_read_back_is_checked() {
        let name = new_pipe();
        assert!(name.starts_with(r"\\.\pipe\tabletist-mcp-"), "{name}");
        assert!(is_pipe(&name));
        assert_ne!(name, new_pipe());
        // Nothing else is taken for one: another computer's pipe least of
        // all, which the key would be sent to.
        for other in [
            r"\\server\pipe\tabletist-mcp-0123456789abcdef0123456789abcdef",
            r"\\.\pipe\tabletist-mcp-",
            r"\\.\pipe\tabletist-mcp-0123456789abcdef0123456789abcdeg",
            r"\\.\pipe\tabletist-mcp-0123456789abcdef0123456789abcdef0",
            "",
        ] {
            assert!(!is_pipe(other), "{other}");
        }
    }

    #[test]
    fn the_command_line_is_ready_once_it_is_worked_out() {
        let line = command_line();
        assert_eq!(command_line_ready(), Some(line));
        assert!(!line.word.is_empty());
    }

    #[tokio::test]
    async fn a_line_is_read_to_its_end_and_no_further() {
        let mut from: &[u8] = b"{\"key\":1}\nafter";
        let line = read_line(&mut from, MAX_LINE).await.unwrap();
        assert_eq!(line.as_deref(), Some(&b"{\"key\":1}"[..]));
        assert_eq!(from, b"after");
        let mut empty: &[u8] = b"";
        assert_eq!(read_line(&mut empty, MAX_LINE).await.unwrap(), None);
        let mut cut: &[u8] = b"no end";
        assert!(read_line(&mut cut, MAX_LINE).await.is_err());
        let long = vec![b'a'; 11];
        let mut long: &[u8] = &long;
        assert!(read_line(&mut long, 10).await.is_err());
        let mut fits: &[u8] = b"aaaaaaaaaa\n";
        assert_eq!(read_line(&mut fits, 10).await.unwrap().unwrap().len(), 10);
    }
}
