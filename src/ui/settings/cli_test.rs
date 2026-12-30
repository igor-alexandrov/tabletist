//! What Settings › Agents & CLI says of the command line, in both looks: what
//! Test command line found, the commands it shows, and Copy agent
//! instructions.

use crate::backend::CliTested;
use crate::i18n::{Locale, gettext, msgid, ngettext};
use crate::model::CliTest;

/// The command line's page on the website.
pub(super) const GUIDE: &str = "https://tabletist.com/command-line/";

/// Where the migration from MCP to the command line is told.
pub(super) const MIGRATION: &str = "https://tabletist.com/mcp-migration/";

/// How a result is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    Quiet,
    Good,
    Warning,
    Bad,
}

/// What a test result says: a line, a hint under it where there is one,
/// and its tone. `terminal` asks for the terminal look's short, lowercase
/// ones.
pub(super) fn said(
    test: &CliTest,
    terminal: bool,
    locale: Locale,
) -> (String, Option<String>, Tone) {
    let say = |id: crate::i18n::Msgid| id.say(locale).into_owned();
    let ours = env!("CARGO_PKG_VERSION");
    match (test, terminal) {
        (CliTest::Untested, false) => (
            say(msgid("Not tested")),
            Some(say(msgid(
                "Runs tabletist doctor: no query, no database opened",
            ))),
            Tone::Quiet,
        ),
        (CliTest::Untested, true) => (say(msgid("not tested")), None, Tone::Quiet),
        (CliTest::Testing, false) => (say(msgid("Testing…")), None, Tone::Quiet),
        (CliTest::Testing, true) => (say(msgid("testing…")), None, Tone::Warning),
        (CliTest::Tested(tested), _) => match tested {
            CliTested::Ready { connections } => {
                let line = match terminal {
                    false => ngettext(
                        locale,
                        "Ready: {n} connection open to programmatic access",
                        "Ready: {n} connections open to programmatic access",
                        *connections,
                    ),
                    true => ngettext(
                        locale,
                        "ready · {n} connection",
                        "ready · {n} connections",
                        *connections,
                    ),
                };
                let n = crate::i18n::number(locale, *connections);
                (line.replace("{n}", &n), None, Tone::Good)
            }
            CliTested::NoConnections => match terminal {
                false => (
                    say(msgid("No connection is open to programmatic access")),
                    Some(say(msgid(
                        "Set a connection's access to Read in Connections.",
                    ))),
                    Tone::Warning,
                ),
                true => (
                    say(msgid("no connection open")),
                    Some(say(msgid("set one to read in connections"))),
                    Tone::Warning,
                ),
            },
            CliTested::AccessOff => match terminal {
                false => (
                    say(msgid("Programmatic access is off")),
                    Some(say(msgid("Turn on Allow programmatic access above."))),
                    Tone::Bad,
                ),
                true => (
                    say(msgid("access is off")),
                    Some(say(msgid("turn on allow programmatic access"))),
                    Tone::Bad,
                ),
            },
            CliTested::PolicyOff => match terminal {
                false => (
                    say(msgid(
                        "Your administrator's policy turns programmatic access off",
                    )),
                    Some(say(msgid("Ask your administrator."))),
                    Tone::Bad,
                ),
                true => (
                    say(msgid("off by your administrator's policy")),
                    None,
                    Tone::Bad,
                ),
            },
            CliTested::Unreachable => match terminal {
                false => (
                    say(msgid("The command line could not reach Tabletist")),
                    Some(say(msgid(
                        "Quit Tabletist and open it again. If it goes on, see Command line on the website.",
                    ))),
                    Tone::Bad,
                ),
                true => (
                    say(msgid("not reached")),
                    Some(say(msgid("quit tabletist and open it again"))),
                    Tone::Bad,
                ),
            },
            CliTested::OtherVersion { theirs } => {
                let hint = match theirs.is_empty() {
                    true => gettext(
                        locale,
                        "It is older than this Tabletist. Update it, or name this one by its path.",
                    )
                    .into_owned(),
                    false => gettext(
                        locale,
                        "It is {theirs}, and this is {ours}. Update it, or name this one by its path.",
                    )
                    .replace("{theirs}", theirs)
                    .replace("{ours}", ours),
                };
                match terminal {
                    false => (
                        say(msgid("This command line is a different version")),
                        Some(hint),
                        Tone::Bad,
                    ),
                    true => (
                        say(msgid("different version")),
                        Some(match theirs.is_empty() {
                            true => {
                                gettext(locale, "older, this is {ours}").replace("{ours}", ours)
                            }
                            false => gettext(locale, "{theirs}, this is {ours}")
                                .replace("{theirs}", theirs)
                                .replace("{ours}", ours),
                        }),
                        Tone::Bad,
                    ),
                }
            }
            CliTested::NotFound => match terminal {
                false => (
                    say(msgid("The tabletist program was not found")),
                    Some(say(msgid(
                        "Name it by its path, as Copy agent instructions does.",
                    ))),
                    Tone::Bad,
                ),
                true => (
                    say(msgid("program not found")),
                    Some(say(msgid("name it by its path"))),
                    Tone::Bad,
                ),
            },
        },
    }
}

/// The program as the shown commands name it: a moment's `tabletist`
/// while it is worked out, which asks for a frame to show it once it is.
pub(super) fn word(ctx: &egui::Context) -> &'static str {
    match crate::endpoint::command_line_ready() {
        Some(line) => &line.word,
        None => {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            "tabletist"
        }
    }
}

/// `name` as a shell reads it back, as one argument, or the placeholder
/// where it cannot be written so.
pub(super) fn quoted(name: &str) -> String {
    crate::endpoint::shell_argument(name).unwrap_or_else(|| "<connection>".to_owned())
}

/// The commands the pane shows: on `example`, the first connection open
/// to programmatic access, or a placeholder. Where that connection offers
/// its published queries alone (`published`), they are what it shows: the
/// list, one query's parameters, and a run with its values on standard
/// input. A name that starts with `-` comes after `--`, past the options,
/// so it is not read as one.
pub(super) fn commands(word: &str, example: Option<&str>, published: bool) -> String {
    let connection = example.map_or_else(|| "<connection>".to_owned(), quoted);
    // The name as the program gets it, past the shell's quotes.
    let dashed = example.is_some_and(|name| name.starts_with('-')) && connection != "<connection>";
    match (published, dashed) {
        (true, true) => format!(
            "{word} connections\n{word} queries -- {connection}\n\
             {word} queries -- {connection} <query>\n\
             {word} run --params-stdin -- {connection} <query>"
        ),
        (true, false) => format!(
            "{word} connections\n{word} queries {connection}\n\
             {word} queries {connection} <query>\n\
             {word} run {connection} <query> --params-stdin"
        ),
        (false, true) => format!(
            "{word} connections\n{word} describe -- {connection} <table>\n\
             {word} query --stdin -- {connection}"
        ),
        (false, false) => format!(
            "{word} connections\n{word} describe {connection} <table>\n\
             {word} query {connection} --stdin"
        ),
    }
}

/// Puts the agent instructions on the clipboard, naming the program as
/// a shell finds it, and says so. Nothing while that is still being
/// worked out, as the app starts.
pub(super) fn copy_instructions(ctx: &egui::Context, locale: Locale) {
    if let Some(line) = crate::endpoint::command_line_ready() {
        ctx.copy_text(crate::cli::agent_instructions(&line.word));
        crate::ui::toast::say(ctx, &gettext(locale, "Copied the agent instructions"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_quote_the_connection_and_name_the_program() {
        let shown = commands("tabletist", Some("Bookshop · production"), false);
        let expected = match cfg!(windows) {
            true => "tabletist describe \"Bookshop · production\" <table>",
            false => "tabletist describe 'Bookshop · production' <table>",
        };
        assert_eq!(shown.lines().nth(1), Some(expected));
        let path = "'/opt/My Apps/tabletist'";
        let shown = commands(path, None, false);
        assert!(shown.lines().all(|line| line.starts_with(path)), "{shown}");
        assert!(shown.contains("query <connection> --stdin"));
        assert_eq!(quoted("Bookshop"), "Bookshop");
        // A name read as an option otherwise comes after `--`, quoted or not.
        let shown = commands("tabletist", Some("-Production"), false);
        assert_eq!(
            shown.lines().skip(1).collect::<Vec<_>>(),
            [
                "tabletist describe -- -Production <table>",
                "tabletist query --stdin -- -Production"
            ]
        );
        let name = quoted("-Production · dev");
        assert_ne!(name, "-Production · dev");
        let shown = commands("tabletist", Some("-Production · dev"), false);
        assert_eq!(
            shown.lines().skip(1).collect::<Vec<_>>(),
            [
                format!("tabletist describe -- {name} <table>"),
                format!("tabletist query --stdin -- {name}")
            ]
        );
        match cfg!(windows) {
            // What PowerShell, the Command Prompt or a program's reading
            // of its arguments would change is not written at all.
            true => {
                assert_eq!(quoted("a \"b\""), "<connection>");
                assert_eq!(quoted("Prod $env:USERNAME"), "<connection>");
                assert_eq!(quoted("Sales %USERPROFILE%"), "<connection>");
                assert_eq!(quoted("Bookshop · dev"), "\"Bookshop · dev\"");
            }
            // Nothing in single quotes is expanded, and a quote of the name
            // ends them, is written as it is, and opens them again.
            false => {
                assert_eq!(quoted("Prod $USER"), "'Prod $USER'");
                assert_eq!(quoted("a`id`b!"), "'a`id`b!'");
                assert_eq!(quoted("Ada's"), r#"'Ada'\''s'"#);
            }
        }
    }

    #[test]
    fn a_connection_open_for_its_published_queries_alone_shows_them() {
        let shown = commands("tabletist", Some("Bookshop"), true);
        assert_eq!(
            shown.lines().collect::<Vec<_>>(),
            [
                "tabletist connections",
                "tabletist queries Bookshop",
                "tabletist queries Bookshop <query>",
                "tabletist run Bookshop <query> --params-stdin",
            ]
        );
        // No statement of one's own is offered there.
        assert!(!shown.contains("query Bookshop --stdin"), "{shown}");
        let shown = commands("tabletist", Some("-Production"), true);
        assert_eq!(
            shown.lines().skip(1).collect::<Vec<_>>(),
            [
                "tabletist queries -- -Production",
                "tabletist queries -- -Production <query>",
                "tabletist run --params-stdin -- -Production <query>",
            ]
        );
        // Each parses as the program reads it.
        for line in commands("tabletist", Some("Bookshop"), true).lines() {
            let words: Vec<&str> = line
                .split_whitespace()
                .map(|word| {
                    if word == "<query>" {
                        "monthly_revenue"
                    } else {
                        word
                    }
                })
                .collect();
            use clap::Parser as _;
            crate::entrypoint::Cli::try_parse_from(words).unwrap();
        }
    }

    #[test]
    fn every_result_says_something_in_both_looks() {
        let results = [
            CliTested::Ready { connections: 2 },
            CliTested::NoConnections,
            CliTested::AccessOff,
            CliTested::PolicyOff,
            CliTested::Unreachable,
            CliTested::OtherVersion {
                theirs: "0.1.0".into(),
            },
            CliTested::OtherVersion {
                theirs: String::new(),
            },
            CliTested::NotFound,
        ];
        for tested in results {
            let test = CliTest::Tested(tested.clone());
            let (line, hint, tone) = said(&test, false, Locale::English);
            assert!(!line.is_empty(), "{tested:?}");
            assert_eq!(hint.is_some(), tone != Tone::Good, "{tested:?}");
            let (short, hint, _) = said(&test, true, Locale::English);
            assert_eq!(short, short.to_lowercase(), "{tested:?}");
            // The policy's line says it whole.
            let more = tone != Tone::Good && tested != CliTested::PolicyOff;
            assert_eq!(hint.is_some(), more, "{tested:?}");
            let hint = hint.unwrap_or_default();
            assert_eq!(hint, hint.to_lowercase(), "{tested:?}");
        }
        let (ready, _, _) = said(
            &CliTest::Tested(CliTested::Ready { connections: 2 }),
            false,
            Locale::English,
        );
        assert_eq!(ready, "Ready: 2 connections open to programmatic access");
    }
}
