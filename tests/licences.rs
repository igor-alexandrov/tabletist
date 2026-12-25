//! `LICENSE` holds the MIT text alone, so GitHub and other licence
//! detectors read it as MIT. What Tabletist bundles under licences of its
//! own is in `THIRD_PARTY_NOTICES.md`, which ships wherever `LICENSE` does.

const LICENSE: &str = include_str!("../LICENSE");
const NOTICES: &str = include_str!("../THIRD_PARTY_NOTICES.md");

/// What ships `LICENSE`: the release archives, the standalone command
/// line's archive and its Homebrew formula, the Windows installer and the
/// AUR's two packages.
const PACKAGING: &[(&str, &str)] = &[
    (
        "packaging/cli/archive.sh",
        include_str!("../packaging/cli/archive.sh"),
    ),
    (
        "packaging/homebrew/tabletist-cli-formula.rb.in",
        include_str!("../packaging/homebrew/tabletist-cli-formula.rb.in"),
    ),
    (
        ".github/workflows/release.yml",
        include_str!("../.github/workflows/release.yml"),
    ),
    (
        "packaging/windows/tabletist.iss",
        include_str!("../packaging/windows/tabletist.iss"),
    ),
    (
        "packaging/arch/tabletist/PKGBUILD.in",
        include_str!("../packaging/arch/tabletist/PKGBUILD.in"),
    ),
    (
        "packaging/arch/tabletist-bin/PKGBUILD.in",
        include_str!("../packaging/arch/tabletist-bin/PKGBUILD.in"),
    ),
];

#[test]
fn the_licence_is_the_mit_text_alone() {
    // A Windows checkout may have CRLF line endings.
    let licence = LICENSE.replace("\r\n", "\n");
    assert!(licence.starts_with("MIT License"));
    assert!(
        licence
            .trim_end()
            .ends_with("OTHER DEALINGS IN THE\nSOFTWARE."),
        "LICENSE goes on after the MIT text: GitHub then reads it as \"Other\". \
         Notices for what Tabletist bundles go in THIRD_PARTY_NOTICES.md."
    );
}

/// Each licence text under `assets/` is named in the notices.
#[test]
fn the_notices_name_every_bundled_licence() {
    let root = env!("CARGO_MANIFEST_DIR");
    let mut texts = vec!["assets/icons/LICENSE.txt".to_owned()];
    for entry in std::fs::read_dir(format!("{root}/assets/fonts")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with("-OFL.txt") {
            texts.push(format!("assets/fonts/{name}"));
        }
    }
    assert!(texts.len() > 1, "no font licences found under assets/fonts");
    for text in texts {
        assert!(
            NOTICES.contains(&text),
            "THIRD_PARTY_NOTICES.md does not name {text}"
        );
    }
}

/// Whether a line names the file `LICENSE`, not `LICENSE.txt` or a word
/// that holds it.
fn names_licence(line: &str) -> bool {
    line.match_indices("LICENSE").any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + "LICENSE".len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
    })
}

/// Each line that ships `LICENSE` ships the notices too, or has a twin that
/// does: the same line with `THIRD_PARTY_NOTICES.md` for `LICENSE`.
#[test]
fn the_notices_ship_wherever_the_licence_does() {
    for (path, text) in PACKAGING {
        let lines: Vec<&str> = text.lines().collect();
        let shipping: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|line| names_licence(line))
            // Inno Setup's licence page takes one file: the app's own.
            .filter(|line| !line.trim_start().starts_with("LicenseFile="))
            .collect();
        assert!(!shipping.is_empty(), "{path} no longer ships LICENSE");
        for line in shipping {
            let twin = line.replace("LICENSE", "THIRD_PARTY_NOTICES.md");
            assert!(
                line.contains("THIRD_PARTY_NOTICES.md") || lines.contains(&twin.as_str()),
                "{path} ships LICENSE without THIRD_PARTY_NOTICES.md:\n{line}"
            );
        }
    }
}
