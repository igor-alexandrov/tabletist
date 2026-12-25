//! `tabletist-runtime` builds the standalone command line, which runs where there is
//! no window, no desktop session and no keyring: neither its manifest nor
//! its sources name the desktop's crates, MCP, or anything that draws,
//! keeps secrets in a keyring, talks to a session bus or updates the app.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

/// The dependencies that would bring the desktop in.
const FORBIDDEN: [&str; 17] = [
    "tabletist",
    "tabletist-core",
    "tabletist-mcp",
    "tabletist-menubar",
    "tabletist-appkit",
    "rmcp",
    "egui",
    "eframe",
    "winit",
    "fastframe",
    "keyring",
    "secret-service",
    "zbus",
    "rfd",
    "notify",
    "ureq",
    "security-framework",
];

/// The names its sources would use them by.
const FORBIDDEN_PATHS: [&str; 13] = [
    "tabletist_core::",
    "tabletist_mcp::",
    "rmcp::",
    "egui::",
    "eframe::",
    "winit::",
    "fastframe_",
    "keyring_core",
    "secret_service::",
    "zbus::",
    "rfd::",
    "notify::",
    "ureq::",
];

/// Every dependency the manifest names, under any of its dependency
/// tables.
fn dependencies() -> Vec<String> {
    let manifest =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let mut named = Vec::new();
    let mut within = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            within = line.contains("dependencies");
            continue;
        }
        if within && !line.starts_with('#') && line.contains('=') {
            named.push(line.split('=').next().unwrap().trim().to_owned());
        }
    }
    named
}

fn sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            into.push(path);
        }
    }
}

#[test]
fn its_manifest_names_nothing_of_the_desktop() {
    let named = dependencies();
    assert!(
        named.iter().any(|name| name == "tabletist-access"),
        "{named:?}"
    );
    for name in &named {
        for theirs in FORBIDDEN {
            // A family of crates by its prefix (`egui-winit`,
            // `fastframe-dirs`, `keyring-core`); the workspace's by name.
            let family =
                !theirs.starts_with("tabletist") && name.starts_with(&format!("{theirs}-"));
            assert!(
                !(name == theirs || family),
                "tabletist-runtime depends on {name}"
            );
        }
    }
}

#[test]
fn its_sources_name_nothing_of_the_desktop() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&root.join("src"), &mut files);
    assert!(!files.is_empty());
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for name in FORBIDDEN_PATHS {
            assert!(!text.contains(name), "{} names {name}", file.display());
        }
    }
}
