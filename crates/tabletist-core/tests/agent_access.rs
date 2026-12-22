//! No code reads an agent access level as a yes or a no: Off, Published
//! and Read are matched, each, and ordered only where the ordering rules
//! are kept (`connections.rs`, the approvals and the administrator's
//! policy). A comparison elsewhere would read Published as Read, or as
//! Off, without anyone deciding which.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

/// Where a level may be compared.
const ORDERING_KEPT: [&str; 4] = [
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

#[test]
fn no_level_is_compared_outside_the_ordering_rules() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&root.join("crates/tabletist-core/src"), &mut files);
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
        // What follows a file's tests module is its tests.
        let code = text.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
        for (number, line) in code.lines().enumerate() {
            if compares(line) {
                found.push(format!("{relative}:{}: {}", number + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "levels compared:\n{}", found.join("\n"));
}

#[test]
fn the_scan_sees_a_comparison() {
    assert!(compares("if saved.agents.access == AgentAccess::Read {"));
    assert!(compares("matches!(access, AgentAccess::Read)"));
    assert!(compares("if saved.agents.access > in_force {"));
    assert!(!compares("AgentAccess::Off => palette.dim,"));
    assert!(!compares("// == AgentAccess::Read"));
}
