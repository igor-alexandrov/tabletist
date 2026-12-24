//! MCP is the legacy way in, and stays at the edge of the core: one line of
//! the listener hands an MCP session to `tabletist_mcp`, and `relay` is
//! what `tabletist mcp` runs. The command line, the endpoint and the rest
//! of the backend name neither, so taking MCP out later deletes that line,
//! that module and a dependency, and rewrites nothing the command line
//! stands on. The MCP SDK itself is never named here.

use std::path::{Path, PathBuf};

/// Every Rust file under `src`, by its path from the crate's directory,
/// with its text and without its unit tests, which may drive an MCP
/// session to test the listener.
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, into: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read a source directory") {
            let path = entry.expect("read a directory entry").path();
            if path.is_dir() {
                walk(&path, into);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                into.push(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paths = Vec::new();
    walk(&root.join("src"), &mut paths);
    assert!(paths.len() > 50, "found the sources: {paths:?}");
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let name = path.strip_prefix(root).expect("a path under the crate");
            // Windows checks the sources out with CRLF line ends.
            let text = std::fs::read_to_string(&path)
                .expect("read a source file")
                .replace("\r\n", "\n");
            let code = match text.find("#[cfg(test)]\nmod tests") {
                Some(at) => text[..at].to_owned(),
                None => text,
            };
            (name.display().to_string().replace('\\', "/"), code)
        })
        .collect()
}

/// The lines of `code` that are not comments.
fn code_lines(code: &str) -> impl Iterator<Item = &str> {
    code.lines().filter(|line| {
        let line = line.trim_start();
        !line.starts_with("//")
    })
}

#[test]
fn only_the_listener_names_the_mcp_adapter() {
    let mut naming = Vec::new();
    for (name, code) in sources() {
        let lines = code_lines(&code)
            .filter(|line| line.contains("tabletist_mcp"))
            .count();
        if lines > 0 {
            naming.push((name, lines));
        }
    }
    assert_eq!(
        naming,
        vec![("src/backend/agents/listen.rs".to_owned(), 1)],
        "only one line of the listener hands a session to MCP's crate"
    );
}

#[test]
fn the_command_line_and_the_endpoint_stand_without_the_relay() {
    for (name, code) in sources() {
        let shared = name == "src/cli.rs"
            || name.starts_with("src/cli/")
            || name == "src/endpoint.rs"
            || name.starts_with("src/endpoint/");
        if !shared {
            continue;
        }
        for line in code_lines(&code) {
            assert!(
                !line.contains("relay::") && !line.contains("tabletist_mcp"),
                "{name} names MCP's relay or crate: {line}"
            );
        }
    }
}

#[test]
fn the_core_never_names_the_mcp_sdk() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        !manifest
            .lines()
            .any(|line| line.trim_start().starts_with("rmcp")),
        "the core depends on the MCP SDK"
    );
    for (name, code) in sources() {
        assert!(
            !code_lines(&code).any(|line| line.contains("rmcp")),
            "{name} names the MCP SDK"
        );
    }
}
