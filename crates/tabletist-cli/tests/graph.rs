//! The standalone program's whole dependency graph, as Cargo resolves it
//! from the lock file for every platform, reaches nothing of the desktop:
//! no GUI toolkit, windowing or display library, no keyring or session
//! bus, no MCP, no updater, no desktop crate of the workspace. A manifest
//! that names none of them could still bring one in through another
//! crate; this follows every normal dependency.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeSet, HashMap};

use serde_json::Value as Json;

/// Whether `name` is a package the standalone program must not link.
fn forbidden(name: &str) -> bool {
    // `security-framework` is the keychain's crate, and is checked apart
    // (`THROUGH`): on macOS rustls-native-certs reads the system's trust
    // store with it for the database drivers' TLS (tabletist-db).
    const EXACT: [&str; 14] = [
        "egui",
        "eframe",
        "winit",
        "glow",
        "glutin",
        "x11rb",
        "x11-dl",
        "zbus",
        "secret-service",
        "keyring-core",
        "rmcp",
        "rfd",
        "notify",
        "ureq",
    ];
    const PREFIXES: [&str; 6] = ["egui", "wayland-", "gtk", "fastframe-", "glutin", "x11"];
    const DESKTOP: [&str; 5] = [
        "tabletist",
        "tabletist-core",
        "tabletist-mcp",
        "tabletist-menubar",
        "tabletist-appkit",
    ];
    EXACT.contains(&name)
        || DESKTOP.contains(&name)
        || PREFIXES.iter().any(|prefix| name.starts_with(prefix))
        || name.ends_with("-keyring-store")
}

/// The one package through which `security-framework` may be reached.
const THROUGH: &str = "rustls-native-certs";

fn keychain(name: &str) -> bool {
    name.starts_with("security-framework")
}

#[test]
fn the_standalone_programs_graph_reaches_nothing_of_the_desktop() {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = std::process::Command::new(cargo)
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .output()
        .unwrap();
    if !output.status.success() {
        // Without the registry's index here, Cargo cannot resolve offline:
        // said, not passed in silence. CI has the index.
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.contains("offline") || said.contains("network"),
            "cargo metadata failed: {said}"
        );
        eprintln!("skipped: cargo cannot resolve the graph offline here: {said}");
        return;
    }
    let metadata: Json = serde_json::from_slice(&output.stdout).unwrap();
    let names: HashMap<&str, &str> = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|package| {
            (
                package["id"].as_str().unwrap(),
                package["name"].as_str().unwrap(),
            )
        })
        .collect();
    let nodes: HashMap<&str, &Json> = metadata["resolve"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| (node["id"].as_str().unwrap(), node))
        .collect();
    let package = |wanted: &str| {
        names
            .iter()
            .find(|(_, name)| **name == wanted)
            .map(|(id, _)| *id)
            .unwrap()
    };
    // Every package a normal dependency reaches from `root`, for any
    // target.
    // The dependencies of a package named `stop` are not followed.
    let reach = |root: &str, stop: Option<&str>| -> BTreeSet<&str> {
        let mut reached = BTreeSet::new();
        let mut waiting = vec![root];
        while let Some(id) = waiting.pop() {
            if !reached.insert(id) || stop == Some(names[id]) {
                continue;
            }
            for dep in nodes[id]["deps"].as_array().unwrap() {
                let normal = dep["dep_kinds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|kind| kind["kind"].is_null());
                if normal {
                    waiting.push(dep["pkg"].as_str().unwrap());
                }
            }
        }
        reached.into_iter().map(|id| names[id]).collect()
    };
    // The walk sees what it is for: the desktop's graph reaches egui.
    let desktop = reach(package("tabletist"), None);
    assert!(desktop.iter().any(|name| forbidden(name)), "{desktop:?}");
    let reached = reach(package("tabletist-cli"), None);
    assert!(reached.contains("tabletist-access"));
    assert!(reached.contains("tabletist-runtime"));
    // And covers every system's own crates, whichever it runs on.
    for own in [
        "rustix",
        "calcifer-macos-acl",
        "win-authorization-sys",
        "win-security-identifier",
        "check_elevation",
        "nt-token",
        "winsafe",
    ] {
        assert!(reached.contains(own), "{own}: {reached:?}");
    }
    // Reads a macOS access control list and asks the directory service who
    // each entry is for, which may ask a server: `doctor` connects to
    // nothing.
    assert!(!reached.contains("exacl"), "{reached:?}");
    let found: Vec<&&str> = reached.iter().filter(|name| forbidden(name)).collect();
    assert!(found.is_empty(), "tabletist-cli reaches {found:?}");
    // The keychain's crate only through the trust store's reader: a walk
    // that does not go on past it reaches none.
    if reached.iter().any(|name| keychain(name)) {
        assert!(reached.contains(THROUGH), "{reached:?}");
    }
    // The walk that stops there still finds another route: the desktop's
    // keychain store reaches the crate itself.
    assert!(
        reach(package("tabletist"), Some(THROUGH))
            .iter()
            .any(|name| keychain(name)),
        "the desktop reaches no keychain crate past {THROUGH}"
    );
    let past: Vec<&str> = reach(package("tabletist-cli"), Some(THROUGH))
        .into_iter()
        .filter(|name| keychain(name))
        .collect();
    assert!(
        past.is_empty(),
        "tabletist-cli reaches {past:?} other than through {THROUGH}"
    );
    eprintln!("tabletist-cli reaches {} packages", reached.len());
}
