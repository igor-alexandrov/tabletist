//! The skill in `skills/tabletist` teaches commands the program parses,
//! and the exit codes it ends with: an example that drifts from clap
//! fails here.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use clap::Parser;
use tabletist::entrypoint::Cli;

const SKILL: &str = include_str!("../skills/tabletist/SKILL.md");

/// Splits a shell line as `sh` would for these examples: words, single
/// and double quotes, and nothing else.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    for character in line.chars() {
        match (quote, character) {
            (None, '\'' | '"') => {
                quote = Some(character);
                started = true;
            }
            (Some(open), _) if character == open => quote = None,
            (None, ' ') => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            _ => {
                word.push(character);
                started = true;
            }
        }
    }
    assert!(quote.is_none(), "an unclosed quote in {line}");
    if started {
        words.push(word);
    }
    words
}

/// Each command in the skill's `sh` blocks, its continued lines joined
/// and a here-document's redirection left off.
fn commands() -> Vec<String> {
    let mut commands = Vec::new();
    let mut in_block = false;
    let mut in_document = false;
    let mut pending = String::new();
    for line in SKILL.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            in_block = line == "```sh";
            in_document = false;
            continue;
        }
        if !in_block || in_document {
            continue;
        }
        let (line, continued) = match line.strip_suffix('\\') {
            Some(line) => (line.trim_end(), true),
            None => (line, false),
        };
        pending.push_str(line);
        pending.push(' ');
        if continued {
            continue;
        }
        let mut command = pending.trim().to_owned();
        pending.clear();
        if let Some((before, _)) = command.split_once("<<") {
            command = before.trim().to_owned();
            in_document = true;
        }
        if command.starts_with("tabletist ") {
            commands.push(command);
        }
    }
    commands
}

#[test]
fn every_example_in_the_skill_parses() {
    let commands = commands();
    assert!(commands.len() >= 10, "{commands:?}");
    for command in &commands {
        let words = words(command);
        if let Err(error) = Cli::try_parse_from(&words) {
            panic!("{command}: {error}");
        }
    }
    // The commands it teaches are all there.
    for taught in ["doctor", "connections", "search", "describe", "query"] {
        assert!(
            commands
                .iter()
                .any(|command| command.starts_with(&format!("tabletist {taught} "))),
            "{taught}"
        );
    }
}

#[test]
fn the_agent_instructions_name_commands_that_parse() {
    let (_, rest) = SKILL
        .split_once("<!-- agent-instructions:start -->")
        .unwrap();
    let (instructions, _) = rest.split_once("<!-- agent-instructions:end -->").unwrap();
    let mut found = 0;
    for span in instructions.split('`').skip(1).step_by(2) {
        let span = span.split_whitespace().collect::<Vec<_>>().join(" ");
        if !span.starts_with("tabletist ") {
            continue;
        }
        let filled = span
            .replace("<connection>", "Bookshop")
            .replace("<text>", "orders")
            .replace("<table>", "orders")
            .replace("<json array>", "[1]");
        if let Err(error) = Cli::try_parse_from(words(&filled)) {
            panic!("{span}: {error}");
        }
        found += 1;
    }
    assert_eq!(found, 5);
}

#[test]
fn the_skills_exit_codes_are_the_programs() {
    let taught: Vec<u8> = SKILL
        .lines()
        .filter_map(|line| line.strip_prefix("| "))
        .filter_map(|line| line.split(" |").next()?.parse().ok())
        .collect();
    let codes: Vec<u8> = tabletist::cli::exit::ALL
        .iter()
        .map(|(code, _)| *code)
        .collect();
    assert_eq!(taught, codes);
}

#[test]
fn the_front_matter_is_an_agent_skill() {
    let (front, _) = SKILL
        .strip_prefix("---\n")
        .unwrap()
        .split_once("\n---\n")
        .unwrap();
    let field = |name: &str| {
        front
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}: ")))
            .unwrap()
    };
    // The name is the folder's, in lowercase letters and hyphens.
    assert_eq!(field("name"), "tabletist");
    let description = field("description");
    assert!((1..=1024).contains(&description.len()));
    for word in ["Use it", "tabletist"] {
        assert!(description.contains(word), "{word}");
    }
}
