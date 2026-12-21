//! The access crate is the shared infrastructure every programmatic way
//! in stands on, so it stands on none of them: no MCP SDK and no MCP
//! adapter, nothing of the app above it, nothing that draws.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::path::Path;

fn manifest() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap()
}

/// Every line of the manifest that names a dependency, under any of its
/// dependency tables.
fn dependencies() -> Vec<String> {
    let mut named = Vec::new();
    let mut within = false;
    for line in manifest().lines() {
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

#[test]
fn it_depends_on_no_protocol_no_app_and_nothing_that_draws() {
    let named = dependencies();
    assert!(named.iter().any(|name| name == "tabletist-db"), "{named:?}");
    for theirs in [
        "rmcp",
        "tabletist-mcp",
        "tabletist-core",
        "tabletist",
        "egui",
        "eframe",
        "winit",
        "fastframe",
        "schemars",
    ] {
        assert!(
            !named
                .iter()
                .any(|name| name == theirs || name.starts_with("egui")),
            "tabletist-access depends on {theirs}: {named:?}"
        );
    }
}

#[test]
fn its_sources_name_no_protocols_types() {
    fn sources(dir: &Path, into: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, into);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                into.push(path);
            }
        }
    }
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for name in ["rmcp", "tabletist_mcp", "tabletist_core", "egui"] {
            assert!(
                !text.contains(name),
                "{} names {name}: the access crate stands on no protocol and no app",
                file.display()
            );
        }
    }
}
