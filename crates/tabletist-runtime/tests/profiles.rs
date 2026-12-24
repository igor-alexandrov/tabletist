//! The profile fixtures: the design's example and a SQLite-only profile
//! are read, and each refused case is refused, saying what its first line
//! says and none of its values.
#![cfg(target_os = "linux")]

use std::path::Path;

use tabletist_runtime::standalone::profile;

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/profiles")
}

#[test]
fn the_examples_are_read() {
    let ci = std::fs::read_to_string(fixtures().join("ci.toml")).unwrap();
    let ci = profile::read("ci", &ci).unwrap();
    assert_eq!(ci.allowed_uids, [997]);
    assert_eq!(ci.connections.len(), 2);
    let shop = std::fs::read_to_string(fixtures().join("shop.toml")).unwrap();
    assert_eq!(profile::read("shop", &shop).unwrap().connections.len(), 1);
}

#[test]
fn each_refused_case_is_refused() {
    let mut read = 0;
    for entry in std::fs::read_dir(fixtures().join("refused")).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let said = text
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("# refused: "))
            .unwrap_or_else(|| panic!("{} says what it is refused for", path.display()));
        let why = profile::read("case", &text)
            .expect_err(&path.display().to_string())
            .to_string();
        assert!(why.contains(said), "{}: {why}", path.display());
        for value in [
            "db.example.com",
            "bastion.example.com",
            "/etc/ca.pem",
            "blue",
        ] {
            assert!(!why.contains(value), "{}: {why}", path.display());
        }
        read += 1;
    }
    assert!(read >= 16);
}
