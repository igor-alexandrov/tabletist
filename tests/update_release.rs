//! What a release gives the updater (fastframe-update): a `checksums.txt`
//! signed with the key the app trusts, and the markers that tell a copy
//! from the download page from one a package manager installed.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use ring::signature::{ED25519, UnparsedPublicKey};

/// A public key from its 64 hex digits, as `assets/update-public-key.hex`
/// holds it and as fastframe-update reads it.
fn key(hex: &str) -> Vec<u8> {
    let hex = hex.trim();
    assert_eq!(hex.len(), 64, "an Ed25519 public key is 64 hex digits");
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

/// `packaging/sign-checksums.sh` signs with OpenSSL; the updater verifies
/// with ring. The fixture was signed by the script with a throwaway key.
#[test]
fn a_signature_from_the_release_script_verifies() {
    let manifest = include_bytes!("fixtures/update/checksums.txt");
    let signature = include_bytes!("fixtures/update/checksums.txt.sig");
    let public = key(include_str!("fixtures/update/public-key.hex"));
    let verifier = UnparsedPublicKey::new(&ED25519, &public);
    assert_eq!(signature.len(), 64);
    verifier.verify(manifest, signature).unwrap();
    let mut changed = manifest.to_vec();
    changed[0] ^= 1;
    assert!(verifier.verify(&changed, signature).is_err());
}

#[test]
fn the_published_key_is_a_key() {
    assert_eq!(
        key(include_str!("../assets/update-public-key.hex")).len(),
        32
    );
}

/// The refusals of `packaging/sign-checksums.sh`: it signs only with the
/// built-in key's pair, leaves no signature behind when it fails, and
/// needs the key set. Linux only: macOS ships a LibreSSL that lacks
/// `-rawin`, and Windows has no bash; the release job runs on Linux.
#[cfg(target_os = "linux")]
#[test]
fn the_release_script_signs_only_with_the_built_in_keys_pair() {
    use std::path::Path;
    use std::process::Command;

    fn generate(dir: &Path, name: &str) -> String {
        let pem = dir.join(name);
        let made = Command::new("openssl")
            .args(["genpkey", "-algorithm", "ed25519", "-out"])
            .arg(&pem)
            .status()
            .unwrap();
        assert!(made.success());
        std::fs::read_to_string(pem).unwrap()
    }

    let dir = tempfile::tempdir().unwrap();
    let signing = generate(dir.path(), "signing.pem");
    let other = generate(dir.path(), "other.pem");

    // The last 32 bytes of the key's DER are the raw public key.
    let der = Command::new("openssl")
        .args(["pkey", "-pubout", "-outform", "DER", "-in"])
        .arg(dir.path().join("signing.pem"))
        .output()
        .unwrap()
        .stdout;
    let raw = &der[der.len() - 32..];
    let hex: String = raw.iter().map(|byte| format!("{byte:02x}")).collect();
    let hex_file = dir.path().join("public-key.hex");
    std::fs::write(&hex_file, format!("{hex}\n")).unwrap();

    let checksums = dir.path().join("checksums.txt");
    std::fs::write(&checksums, "00  tabletist-v0.0.0.tar.gz\n").unwrap();
    let signature = dir.path().join("checksums.txt.sig");
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/packaging/sign-checksums.sh");
    let run_with = |key: Option<&str>, trace: bool| {
        let mut command = Command::new("bash");
        if trace {
            command.arg("-x");
        }
        command.arg(script).arg(&checksums).arg(&hex_file);
        match key {
            Some(key) => command.env("TABLETIST_UPDATE_SIGNING_KEY", key),
            None => command.env_remove("TABLETIST_UPDATE_SIGNING_KEY"),
        };
        command.output().unwrap()
    };
    let run = |key: Option<&str>| run_with(key, false);

    let signed = run(Some(&signing));
    assert!(signed.status.success(), "{signed:?}");
    let bytes = std::fs::read(&signature).unwrap();
    assert_eq!(bytes.len(), 64);
    UnparsedPublicKey::new(&ED25519, raw)
        .verify(&std::fs::read(&checksums).unwrap(), &bytes)
        .unwrap();

    // A stale signature does not survive a refused run.
    std::fs::write(&signature, b"stale").unwrap();
    assert!(!run(Some(&other)).status.success());
    assert!(!signature.exists());

    std::fs::write(&signature, b"stale").unwrap();
    assert!(!run(None).status.success());
    assert!(!signature.exists());

    // Tracing the script never shows the key.
    let traced = run_with(Some(&signing), true);
    assert!(traced.status.success(), "{traced:?}");
    let trace = String::from_utf8_lossy(&traced.stderr);
    assert!(!trace.contains("PRIVATE KEY"), "{trace}");

    // A key file with more than 64 digits is refused, though OpenSSL would
    // ignore the extra bytes.
    std::fs::write(&hex_file, format!("{hex}00\n")).unwrap();
    assert!(!run(Some(&signing)).status.success());
    assert!(!signature.exists());
}

/// fastframe-dirs reads `<slug>-<kind>.txt` and compares its trimmed text
/// with `<slug>-<kind>-v1`. Without a marker, a copy on Linux or Windows
/// never updates itself.
#[test]
fn the_markers_hold_what_the_updater_reads() {
    assert_eq!(
        include_str!("../packaging/tabletist-portable.txt").trim(),
        "tabletist-portable-v1"
    );
    assert_eq!(
        include_str!("../packaging/windows/tabletist-installer.txt").trim(),
        "tabletist-installer-v1"
    );
}

/// The targets the standalone command line is packed for, with the ending
/// of its archive and the program's name in it.
#[cfg(target_os = "linux")]
const CLI_TARGETS: &[(&str, &str, &str)] = &[
    ("x86_64-unknown-linux-gnu", "tar.gz", "tabletist-cli"),
    ("aarch64-unknown-linux-gnu", "tar.gz", "tabletist-cli"),
    ("x86_64-apple-darwin", "tar.gz", "tabletist-cli"),
    ("aarch64-apple-darwin", "tar.gz", "tabletist-cli"),
    ("x86_64-pc-windows-msvc", "zip", "tabletist-cli.exe"),
    ("aarch64-pc-windows-msvc", "zip", "tabletist-cli.exe"),
];

/// The standalone command line's archive (`packaging/cli/archive.sh`) is
/// never one the updater takes for the app's: fastframe-update asks a
/// release for `tabletist-v<version>-<target>` and an ending by its exact
/// name, and finds the program in the folder of that name beside the
/// portable marker. The CLI's archive has another name, another folder and
/// no marker, and the same files give the same bytes.
#[cfg(target_os = "linux")]
#[test]
fn the_cli_archive_is_never_the_apps() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("a program");
    std::fs::write(&binary, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/packaging/cli/archive.sh");
    let pack = |target: &str, out: &std::path::Path| {
        Command::new("bash")
            .arg(script)
            .arg(&binary)
            .arg("v0.12.0")
            .arg(target)
            .arg(out)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env("SOURCE_DATE_EPOCH", "1766534400")
            .output()
            .unwrap()
    };
    for (target, ending, program) in CLI_TARGETS {
        let out = dir.path().join(target);
        let made = pack(target, &out);
        assert!(made.status.success(), "{made:?}");
        let archive = out.join(format!("tabletist-cli-v0.12.0-{target}.{ending}"));
        assert_eq!(
            String::from_utf8_lossy(&made.stdout).trim(),
            archive.display().to_string()
        );
        let listed = if *ending == "zip" {
            Command::new("python3")
                .args(["-c", "import sys, zipfile\nfor name in zipfile.ZipFile(sys.argv[1]).namelist(): print(name)"])
                .arg(&archive)
                .output()
        } else {
            Command::new("tar").arg("-tzf").arg(&archive).output()
        }
        .unwrap();
        assert!(listed.status.success(), "{listed:?}");
        let listed = String::from_utf8(listed.stdout).unwrap();
        let folder = format!("tabletist-cli-v0.12.0-{target}/");
        // Those files and no other: so no marker, and nothing the app or
        // its console program is called.
        let mut files: Vec<&str> = listed
            .lines()
            .map(|line| line.strip_prefix(&folder).unwrap())
            .filter(|line| !line.is_empty())
            .collect();
        files.sort_unstable();
        let mut expected = [
            "LICENSE",
            "README-CLI.md",
            "THIRD_PARTY_NOTICES.md",
            program,
        ];
        expected.sort_unstable();
        assert_eq!(files, expected, "{target}");
        // Packed again, byte for byte the same.
        let first = std::fs::read(&archive).unwrap();
        assert!(pack(target, &out).status.success());
        assert_eq!(std::fs::read(&archive).unwrap(), first);
    }
    for target in ["x86_64-unknown-linux-musl", "macos-universal"] {
        let refused = pack(target, &dir.path().join("refused"));
        assert!(!refused.status.success(), "{target}");
    }
}

/// `release.yml` publishes what `sign` and `publish` download, and both
/// leave out the programs the `macos` job has yet to sign: a bare
/// `tabletist-cli` of one processor, unsigned.
#[test]
fn no_unsigned_macos_program_is_published() {
    let workflow = include_str!("../.github/workflows/release.yml").replace("\r\n", "\n");
    let uploaded: Vec<&str> = workflow
        .lines()
        .filter_map(|line| line.trim().strip_prefix("name: macos-"))
        .filter(|name| !name.starts_with("universal"))
        .collect();
    assert_eq!(uploaded, ["unsigned-cli-${{ matrix.target }}"]);
    let left_out: Vec<&str> = workflow
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pattern: \"!"))
        .collect();
    assert_eq!(left_out.len(), 2, "{left_out:?}");
    for pattern in left_out {
        for name in ["macos-universal-binary", "macos-unsigned-*"] {
            assert!(pattern.contains(name), "{pattern} lets {name} by");
        }
    }
}

/// The formula installs `tabletist-cli` and nothing else, and meets what
/// `brew style`, which the packaging job runs, asks of its text.
fn formula_installs_the_cli_alone(checkout: &str) {
    let formula = checkout.replace("\r\n", "\n");
    let installed: Vec<&str> = formula
        .lines()
        .filter_map(|line| line.trim().strip_prefix("bin.install "))
        .collect();
    assert_eq!(installed, ["\"tabletist-cli\""]);
    assert!(formula.starts_with("class TabletistCli < Formula"));
    assert!(formula.contains("  livecheck do\n    url :stable\n"));
    let said = formula
        .lines()
        .find_map(|line| line.strip_prefix("  desc \""))
        .unwrap()
        .trim_end_matches('"');
    assert!(!said.to_lowercase().contains("command line"), "{said}");
    assert!(said.len() <= 80, "{said}");
}

/// No package of the standalone command line installs a command the desktop
/// app installs: `tabletist`, `tabletist.exe` or `tabletist.com`.
#[test]
fn no_cli_package_installs_the_apps_commands() {
    // As this checkout has it, and with both line ends Git may give it.
    let formula = include_str!("../packaging/homebrew/tabletist-cli-formula.rb.in");
    let lf = formula.replace("\r\n", "\n");
    for checkout in [formula, &lf, &lf.replace('\n', "\r\n")] {
        formula_installs_the_cli_alone(checkout);
    }

    let manifest = include_str!("../packaging/winget/cli/Tabletist.TabletistCLI.installer.yaml.in");
    let values = |key: &str| -> Vec<&str> {
        manifest
            .lines()
            .filter_map(|line| {
                line.trim_start_matches([' ', '-'])
                    .strip_prefix(key)?
                    .strip_prefix(": ")
            })
            .collect()
    };
    assert_eq!(values("PackageIdentifier"), ["Tabletist.TabletistCLI"]);
    assert_eq!(values("PortableCommandAlias"), ["tabletist-cli"; 2]);
    let programs = values("RelativeFilePath");
    assert_eq!(programs.len(), 2);
    for program in programs {
        assert!(program.ends_with("\\tabletist-cli.exe"), "{program}");
    }
}

/// One job of `release.yml`, without its comments.
fn release_job(name: &str) -> String {
    let workflow = include_str!("../.github/workflows/release.yml").replace("\r\n", "\n");
    let start = workflow.find(&format!("\n  {name}:\n")).unwrap() + 1;
    let lines = workflow[start..].lines();
    let mut job: Vec<&str> = Vec::new();
    for line in lines {
        let another = line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(':');
        if another && !job.is_empty() {
            break;
        }
        if !line.trim_start().starts_with('#') {
            job.push(line);
        }
    }
    job.join("\n")
}

#[test]
fn the_release_updates_the_tap_we_document() {
    let job = release_job("homebrew");
    assert!(job.contains("git clone git@github.com:tabletist/homebrew-tap.git"));
    assert!(job.contains("git push origin HEAD:main"));
    let install = "brew install tabletist/tap/tabletist";
    assert!(include_str!("../README.md").contains(install));
    assert!(include_str!("../docs/src/content/docs/download.md").contains(install));
}

/// The job with the signing keychain builds nothing and runs nothing that
/// was built: a program could sign with the keychain's identity. The packed
/// programs run in a job with no secret and no token, before anything is
/// published.
#[test]
fn the_signing_job_runs_no_built_program() {
    let signing = release_job("macos");
    assert!(signing.contains("security create-keychain"));
    for running in [
        "--version",
        "check.sh",
        "smoke",
        "cargo ",
        "tar x",
        "\"$packed\"",
    ] {
        assert!(!signing.contains(running), "the signing job has {running}");
    }
    let check = release_job("cli-macos-check");
    assert!(check.contains("tabletist-cli\" --version"));
    assert!(check.contains("codesign --verify --strict"));
    assert!(check.contains("permissions: {}"));
    for kept in ["secrets.", "keychain", "github.token", "actions/checkout"] {
        assert!(!check.contains(kept), "the check has {kept}");
    }
    for target in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        assert!(check.contains(target), "{target}");
    }
    assert!(release_job("sign").contains("cli-macos-check]"));
}

/// Signing waits on Apple and may have to be tried again days later: both
/// unsigned programs it takes are still there.
#[test]
fn what_is_signed_is_kept_for_another_try() {
    for (job, artifact) in [
        ("macos-build", "name: macos-universal-binary"),
        ("cli-macos-build", "name: macos-unsigned-cli-"),
    ] {
        let job = release_job(job);
        assert!(job.contains(artifact), "{job}");
        assert!(job.contains("retention-days: 15"), "{job}");
    }
}

/// `packaging/homebrew/render.sh` puts the base URL in as it is, whatever
/// `sed` would make of its characters.
#[cfg(target_os = "linux")]
#[test]
fn a_formulas_base_url_is_put_in_as_it_is() {
    let root = env!("CARGO_MANIFEST_DIR");
    let dir = tempfile::tempdir().unwrap();
    let checksums = dir.path().join("checksums.txt");
    let sums: String = ["aarch64", "x86_64"]
        .iter()
        .map(|arch| {
            format!(
                "{:064}  tabletist-cli-v1.2.3-{arch}-apple-darwin.tar.gz\n",
                0
            )
        })
        .collect();
    std::fs::write(&checksums, sums).unwrap();
    let render = |base: Option<&str>| {
        let output = std::process::Command::new("bash")
            .arg(format!("{root}/packaging/homebrew/render.sh"))
            .arg(format!(
                "{root}/packaging/homebrew/tabletist-cli-formula.rb.in"
            ))
            .arg("1.2.3")
            .arg(&checksums)
            .args(base)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let github = "https://github.com/tabletist/tabletist/releases/download";
    for (given, base) in [
        (None, github),
        (Some("file:///tmp/releases"), "file:///tmp/releases"),
        (Some("file:///tmp/a&b"), "file:///tmp/a&b"),
        (Some(r"file:///tmp/a\1|b\&c"), r"file:///tmp/a\1|b\&c"),
    ] {
        let formula = render(given);
        let url = format!("{base}/v1.2.3/tabletist-cli-v1.2.3-aarch64-apple-darwin.tar.gz");
        assert!(formula.contains(&url), "{url}: {formula}");
        assert!(!formula.contains("@BASE@"), "{formula}");
    }
}

/// `packaging/winget/nested.py`, which `check.sh` asks about each zip: the
/// program must be there under exactly the name its own installer gives.
#[cfg(target_os = "linux")]
#[test]
fn a_winget_zip_holds_the_program_its_manifest_names() {
    let root = env!("CARGO_MANIFEST_DIR");
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("a.zip");
    let folder = "tabletist-cli-v1.2.3-x86_64-pc-windows-msvc";
    let made = std::process::Command::new("python3")
        .args([
            "-c",
            "import sys, zipfile\nzipfile.ZipFile(sys.argv[1], 'w').writestr(sys.argv[2], 'x')",
        ])
        .arg(&zip)
        .arg(format!("{folder}/tabletist-cli.exe"))
        .status()
        .unwrap();
    assert!(made.success());
    let template = include_str!("../packaging/winget/cli/Tabletist.TabletistCLI.installer.yaml.in")
        .replace("@VERSION@", "1.2.3");
    let url =
        format!("https://github.com/tabletist/tabletist/releases/download/v1.2.3/{folder}.zip");
    let named = format!("  - RelativeFilePath: {folder}\\tabletist-cli.exe\n");
    assert_eq!(template.matches(&named).count(), 1);
    let holds = |manifest: &str, url: &str| {
        let file = dir.path().join("installer.yaml");
        std::fs::write(&file, manifest).unwrap();
        std::process::Command::new("python3")
            .arg(format!("{root}/packaging/winget/nested.py"))
            .args([file.as_os_str(), url.as_ref(), zip.as_os_str()])
            .output()
            .unwrap()
    };
    let right = holds(&template, &url);
    assert!(right.status.success(), "{right:?}");
    assert_eq!(
        String::from_utf8_lossy(&right.stdout).trim(),
        format!("{folder}/tabletist-cli.exe")
    );
    // Another folder, another name, part of the name, none, and the other
    // installer's.
    for wrong in [
        "  - RelativeFilePath: missing\\tabletist-cli.exe\n".to_owned(),
        format!("  - RelativeFilePath: {folder}\\tabletist.exe\n"),
        format!("  - RelativeFilePath: {folder}\\tabletist-cli\n"),
        "  - RelativeFilePath: \n".to_owned(),
        String::new(),
    ] {
        let refused = holds(&template.replace(&named, &wrong), &url);
        assert!(!refused.status.success(), "{wrong}");
    }
    let arm = url.replace("x86_64", "aarch64");
    assert!(!holds(&template, &arm).status.success());
    assert!(
        !holds(&template, "https://example.com/a.zip")
            .status
            .success()
    );
}

#[test]
fn packages_link_to_the_current_project() {
    for template in [
        include_str!("../packaging/arch/tabletist/PKGBUILD.in"),
        include_str!("../packaging/arch/tabletist-bin/PKGBUILD.in"),
        include_str!("../packaging/homebrew/tabletist-formula.rb.in"),
        include_str!("../packaging/rpm/tabletist.spec.in"),
        include_str!("../packaging/windows/tabletist.iss"),
        include_str!("../packaging/winget/komac.sh"),
        include_str!("../packaging/winget/Tabletist.Tabletist.installer.yaml.in"),
        include_str!("../packaging/winget/Tabletist.Tabletist.locale.en-US.yaml.in"),
        include_str!("../packaging/winget/cli/Tabletist.TabletistCLI.locale.en-US.yaml.in"),
    ] {
        assert!(
            template.contains("https://github.com/tabletist/tabletist"),
            "{template}"
        );
        assert!(
            !template.contains("github.com/igor-alexandrov/tabletist"),
            "{template}"
        );
        assert!(!template.contains("igor.works/tabletist/"), "{template}");
    }
}
