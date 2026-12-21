//! Where a database is and what opens it never reaches the access crate:
//! it reaches a database through its gateway alone, by a connection's id.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

/// Every source file under `dir`.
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
fn the_crate_never_names_what_opens_a_database() {
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() >= 9, "{files:?}");
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for name in [
            "ConnectSpec",
            "Secrets",
            "HostKeys",
            "connect_with",
            "Connection::connect",
        ] {
            assert!(
                !text.contains(name),
                "{} names {name}: the service reaches a database through its gateway alone",
                file.display()
            );
        }
    }
}
