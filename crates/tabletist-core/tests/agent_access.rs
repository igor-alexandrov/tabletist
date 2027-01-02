//! No code reads an agent access level as a yes or a no: Off, Published
//! and Read are matched, each, and ordered only where the ordering rules
//! are kept (`connections.rs`, the approvals and the administrator's
//! policy). A comparison elsewhere would read Published as Read, or as
//! Off, without anyone deciding which.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

/// Where a level may be compared.
const ORDERING_KEPT: [&str; 6] = [
    "crates/tabletist-runtime/src/access.rs",
    "crates/tabletist-runtime/src/policy/managed.rs",
    "crates/tabletist-core/src/connections.rs",
    "crates/tabletist-core/src/approvals.rs",
    "crates/tabletist-core/src/approvals/",
    "crates/tabletist-core/src/managed.rs",
];

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// Whether `line` compares an access level: a level written with `==`,
/// `!=`, `<`, `>`, `<=`, `>=` or `matches!`, or a level read from a
/// connection put in order.
fn compares(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or_default();
    let named = code.contains("AgentAccess::");
    let equal = code.contains("==") || code.contains("!=") || code.contains("matches!");
    let ordered = [" < ", " > ", " <= ", " >= "]
        .iter()
        .any(|operator| code.contains(operator));
    let level =
        code.contains(".access ") || code.contains("access_of(") || code.contains("agents_access(");
    (named && (equal || ordered)) || (level && ordered)
}

/// How far each line moves the depth of braces, and whether it opens
/// one: what is in a string, a character or a comment is not counted. The
/// state carries from line to line, so a string or a comment over many
/// lines is read as one.
fn braces(text: &str) -> Vec<(i64, bool)> {
    #[derive(Clone, Copy, PartialEq)]
    enum In {
        Code,
        Block(u32),
        Text,
        Raw(usize),
    }
    let mut state = In::Code;
    let mut lines = Vec::new();
    for line in text.lines() {
        let chars: Vec<char> = line.chars().collect();
        let (mut delta, mut opened) = (0i64, false);
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let next = chars.get(i + 1).copied();
            match state {
                In::Block(depth) => {
                    if c == '*' && next == Some('/') {
                        state = if depth == 1 {
                            In::Code
                        } else {
                            In::Block(depth - 1)
                        };
                        i += 1;
                    } else if c == '/' && next == Some('*') {
                        state = In::Block(depth + 1);
                        i += 1;
                    }
                }
                In::Text => {
                    if c == '\\' {
                        i += 1;
                    } else if c == '"' {
                        state = In::Code;
                    }
                }
                In::Raw(hashes) => {
                    if c == '"'
                        && chars[i + 1..]
                            .iter()
                            .take(hashes)
                            .filter(|h| **h == '#')
                            .count()
                            == hashes
                    {
                        state = In::Code;
                        i += hashes;
                    }
                }
                In::Code => match c {
                    '/' if next == Some('/') => break,
                    '/' if next == Some('*') => {
                        state = In::Block(1);
                        i += 1;
                    }
                    '"' => state = In::Text,
                    'r' if next == Some('#') || next == Some('"') => {
                        let hashes = chars[i + 1..].iter().take_while(|h| **h == '#').count();
                        if chars.get(i + 1 + hashes) == Some(&'"')
                            && (i == 0 || !chars[i - 1].is_alphanumeric() && chars[i - 1] != '_')
                        {
                            state = In::Raw(hashes);
                            i += 1 + hashes;
                        }
                    }
                    // A character, `'{'` or `'\''`; a lifetime has no
                    // closing quote two or three on.
                    '\'' => {
                        if next == Some('\\') {
                            if let Some(end) = chars[i + 2..].iter().position(|q| *q == '\'') {
                                i += 2 + end;
                            }
                        } else if chars.get(i + 2) == Some(&'\'') {
                            i += 2;
                        }
                    }
                    '{' => {
                        delta += 1;
                        opened = true;
                    }
                    '}' => delta -= 1,
                    _ => {}
                },
            }
            i += 1;
        }
        // A plain string goes on to the next line; a line comment does not.
        lines.push((delta, opened));
    }
    lines
}

/// Whether an attribute line makes the item under it a test's.
fn test_attribute(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("#[test]")
        || line.starts_with("#[cfg(test)]")
        || line.starts_with("#[tokio::test")
}

/// The lines of `text` that are not of a test item, numbered from 1: an
/// item under `#[cfg(test)]` or `#[test]` is left out whole, a `mod
/// name;` line or a braced item to its closing brace, and nothing after
/// it. Any line endings.
fn production(text: &str) -> Vec<(usize, &str)> {
    let depths = braces(text);
    let mut kept = Vec::new();
    let mut attributed = false;
    // Inside a test item: its depth, and whether its brace opened yet.
    let mut skipping: Option<(i64, bool)> = None;
    for ((index, line), (delta, opens)) in text.lines().enumerate().zip(depths) {
        if let Some((depth, opened)) = skipping.as_mut() {
            *depth += delta;
            *opened |= opens;
            if (*opened && *depth <= 0) || (!*opened && line.trim_end().ends_with(';')) {
                skipping = None;
            }
            continue;
        }
        if test_attribute(line) {
            attributed = true;
            continue;
        }
        if attributed {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("#[") || trimmed.starts_with("//") {
                continue;
            }
            attributed = false;
            let ends = (opens && delta <= 0) || (!opens && trimmed.ends_with(';'));
            if !ends {
                skipping = Some((delta, opens));
            }
            continue;
        }
        kept.push((index + 1, line));
    }
    kept
}

#[test]
fn no_level_is_compared_outside_the_ordering_rules() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&root.join("crates/tabletist-core/src"), &mut files);
    sources(&root.join("crates/tabletist-runtime/src"), &mut files);
    sources(&root.join("src"), &mut files);
    // The app's and core's sources, every one: a scan of nothing finds
    // nothing.
    assert!(files.len() > 200, "{} files", files.len());
    assert!(files.iter().any(|file| file.ends_with("src/app.rs")));
    let mut found = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let tests = relative.ends_with("tests.rs") || relative.contains("/tests/");
        if tests || ORDERING_KEPT.iter().any(|kept| relative.starts_with(kept)) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        // The same lines kept whether the checkout ends lines in LF or CRLF.
        let lf = text.replace("\r\n", "\n");
        let numbers = |text: &str| -> Vec<usize> {
            production(text)
                .into_iter()
                .map(|(number, _)| number)
                .collect()
        };
        assert_eq!(
            numbers(&lf),
            numbers(&lf.replace('\n', "\r\n")),
            "{relative}"
        );
        for (number, line) in production(&text) {
            if compares(line) {
                found.push(format!("{relative}:{number}: {}", line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "levels compared:\n{}", found.join("\n"));
}

/// What starts `op`: the backend the window sends its commands to, and
/// what that calls with the reader it was given. Nothing that serves a
/// program (the gateway, the service, the command line,
/// the standalone service) names it.
#[test]
fn only_the_windows_backend_starts_1passwords_program() {
    const READERS: [&str; 6] = [
        "crates/tabletist-core/src/backend.rs",
        "crates/tabletist-core/src/backend/attach.rs",
        "crates/tabletist-core/src/backend/export.rs",
        "crates/tabletist-core/src/onepassword_cli.rs",
        "crates/tabletist-core/src/onepassword_picker.rs",
        "crates/tabletist-core/src/password_from.rs",
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for folder in ["core", "access", "runtime", "cli", "db"] {
        sources(
            &root.join(format!("crates/tabletist-{folder}/src")),
            &mut files,
        );
    }
    sources(&root.join("src"), &mut files);
    let mut named = std::collections::BTreeSet::new();
    let mut made = Vec::new();
    for file in files {
        let relative = file.strip_prefix(&root).unwrap().to_string_lossy();
        let relative = relative.replace('\\', "/");
        if relative.ends_with("tests.rs") || relative.contains("/tests/") {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        for (_, line) in production(&text) {
            let code = line.split("//").next().unwrap_or_default();
            let after = code.split_once("onepassword_cli::");
            if after.is_some_and(|(_, names)| names.contains("Cli")) {
                named.insert(relative.clone());
            }
            if code.contains("Cli::installed()") {
                made.push(relative.clone());
            }
        }
    }
    for file in &named {
        assert!(READERS.contains(&file.as_str()), "{file}");
    }
    assert!(named.contains(READERS[0]), "{named:?}");
    assert_eq!(made, [READERS[0]]);
}

/// A file with an external tests module first, an inline one, a test
/// function, and production code after each, as Windows checks it out
/// (CRLF) and as Unix does (LF).
const MIXED: &str = r#"#[cfg(test)]
mod keyboard_tests;

fn production_one(access: AgentAccess) -> bool {
    access == AgentAccess::Read
}

#[cfg(test)]
mod tests {
    #[test]
    fn inside() {
        assert!(saved.agents.access == AgentAccess::Read);
        let text = "}}}";
        let brace = '}';
        /* } */
    }
}

fn production_two(saved: &Saved) -> bool {
    saved.agents.access > in_force
}

#[test]
fn a_test_function() {
    assert!(matches!(access, AgentAccess::Off));
}

fn production_three() -> bool { matches!(access, AgentAccess::Off) }
"#;

#[test]
fn the_scan_skips_test_items_and_nothing_else_whatever_the_line_endings() {
    for text in [MIXED.to_owned(), MIXED.replace('\n', "\r\n")] {
        let found: Vec<usize> = production(&text)
            .into_iter()
            .filter(|(_, line)| compares(line))
            .map(|(number, _)| number)
            .collect();
        assert_eq!(found, [5, 20, 28], "{:?}", text.contains('\r'));
    }
}

#[test]
fn the_scan_sees_a_comparison() {
    assert!(compares("if saved.agents.access == AgentAccess::Read {"));
    assert!(compares("matches!(access, AgentAccess::Read)"));
    assert!(compares("if saved.agents.access > in_force {"));
    assert!(!compares("AgentAccess::Off => palette.dim,"));
    assert!(!compares("// == AgentAccess::Read"));
}
