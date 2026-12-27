//! `tabletist-cli`'s help, as the built program says it on every path:
//! `--help`, each command's `--help`, `help`, `help COMMAND`, both as
//! JSON, and the completion scripts. Each teaches this program and its
//! `--profile`, never the desktop's commands or a running app; each
//! example parses; a refused command says so and has no example.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::process::{Command, Stdio};

const PROGRAM: &str = env!("CARGO_BIN_EXE_tabletist-cli");

const COMMANDS: [&str; 20] = [
    "mcp",
    "connections",
    "capabilities",
    "schemas",
    "tables",
    "describe",
    "search",
    "query",
    "queries",
    "run",
    "propose",
    "proposal",
    "keys",
    "inspect",
    "ttl",
    "serve",
    "service",
    "doctor",
    "completions",
    "help",
];

const REFUSED: [&str; 8] = [
    "mcp", "propose", "proposal", "keys", "inspect", "ttl", "serve", "service",
];

fn said(words: &[&str]) -> String {
    let output = Command::new(PROGRAM)
        .args(words)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{words:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// What no standalone help says: the desktop's way in.
fn assert_standalone(words: &[&str], text: &str) {
    for desktop in [
        "through the running Tabletist",
        "Settings ›",
        "Allow programmatic access",
        "the person shared",
        "Bookshop · ",
    ] {
        assert!(
            !text.contains(desktop),
            "{words:?} says {desktop:?}:\n{text}"
        );
    }
    // `tabletist` alone is the desktop program; named here only as
    // `tabletist --standalone`, which runs this same code.
    for (at, _) in text.match_indices("tabletist ") {
        let before = text[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            continue;
        }
        assert!(
            text[at..].starts_with("tabletist --standalone"),
            "{words:?} names the desktop program: {}",
            &text[at..(at + 60).min(text.len())]
        );
    }
}

/// Shell words, as these examples need: single quotes, and a `<` that
/// ends the program's part.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut started = false;
    for c in line.chars() {
        match (quoted, c) {
            (false, '\'') | (true, '\'') => {
                quoted = !quoted;
                started = true;
            }
            (false, '<') => break,
            (false, ' ') => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            _ => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

#[test]
fn every_help_path_teaches_this_program() {
    let top = said(&["--help"]);
    assert_standalone(&["--help"], &top);
    for refused in REFUSED {
        let line = top
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("{refused} ")))
            .unwrap();
        assert!(line.contains("Not available in standalone mode"), "{line}");
    }
    assert!(top.contains("3 profile, policy or audit log unavailable"));
    assert_standalone(&["help"], &said(&["help"]));
    for name in COMMANDS {
        for words in [vec![name, "--help"], vec!["help", name]] {
            if words[0] == "help" && words[1] == "help" {
                continue;
            }
            let text = said(&words);
            assert_standalone(&words, &text);
            if REFUSED.contains(&name) {
                assert!(text.contains("not_in_standalone"), "{words:?}");
                assert!(!text.contains("Examples:"), "{words:?}");
            }
        }
    }
    for name in ["query", "describe", "run"] {
        let text = said(&[name, "--help"]);
        assert!(text.contains("--compact"), "{name}");
        for flag in ["--investigation", "--reference"] {
            let (_, after) = text.split_once(flag).unwrap();
            let next: String = after.lines().take(2).collect();
            assert!(
                next.contains("Not available in standalone mode"),
                "{name}: {next}"
            );
        }
    }
    let doctor = said(&["doctor", "--help"]);
    assert!(doctor.contains("opens no database"), "{doctor}");
    assert!(doctor.contains("asks no app"), "{doctor}");
}

#[test]
fn the_help_as_json_teaches_this_program_and_its_examples_parse() {
    let program: serde_json::Value = serde_json::from_str(&said(&["help", "--json"])).unwrap();
    assert_eq!(program["name"], "tabletist-cli");
    assert_standalone(&["help", "--json"], &program.to_string());
    let mut examples = 0;
    for command in program["commands"].as_array().unwrap() {
        let name = command["name"].as_str().unwrap();
        let one: serde_json::Value =
            serde_json::from_str(&said(&["help", name, "--json"])).unwrap();
        assert_standalone(&["help", name, "--json"], &one.to_string());
        assert_eq!(one["examples"], command["examples"], "{name}");
        if REFUSED.contains(&name) {
            assert_eq!(command["standalone"], "refused");
            assert!(command["examples"].as_array().unwrap().is_empty(), "{name}");
            continue;
        }
        for example in command["examples"].as_array().unwrap() {
            let example = example.as_str().unwrap();
            assert!(
                example.starts_with(&format!("tabletist-cli --profile ci {name}")),
                "{example}"
            );
            if let Err(error) =
                tabletist_cli::standalone::command().try_get_matches_from(words(example))
            {
                panic!("{example}: {error}");
            }
            examples += 1;
        }
    }
    assert!(examples >= 20, "{examples}");
}

#[test]
fn the_completions_describe_standalone_mode() {
    for shell in ["bash", "zsh", "fish"] {
        let script = said(&["completions", shell]);
        assert!(script.contains("tabletist-cli"), "{shell}");
        for desktop in ["running Tabletist", "the person shared"] {
            assert!(!script.contains(desktop), "{shell}: {desktop}");
        }
    }
    let zsh = said(&["completions", "zsh"]);
    assert!(zsh.contains("Not available in standalone mode"));
}
