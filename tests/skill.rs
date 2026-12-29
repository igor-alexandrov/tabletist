//! The skill in `skills/tabletist` teaches commands the program parses,
//! and the exit codes it ends with, and so do the website's pages on the
//! command line: an example that drifts from clap fails here. A
//! `tabletist-cli` line is parsed by that program's own definition.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use clap::Parser;
use tabletist::entrypoint::Cli;

const SKILL: &str = include_str!("../skills/tabletist/SKILL.md");

/// The website's pages that show commands.
const PAGES: [(&str, &str); 5] = [
    (
        "command-line",
        include_str!("../docs/src/content/docs/command-line.md"),
    ),
    ("agents", include_str!("../docs/src/content/docs/agents.md")),
    (
        "mcp-migration",
        include_str!("../docs/src/content/docs/mcp-migration.md"),
    ),
    (
        "database-mcp-server",
        include_str!("../docs/src/content/docs/database-mcp-server.md"),
    ),
    (
        "standalone-command-line",
        include_str!("../docs/src/content/docs/standalone-command-line.md"),
    ),
];

/// `command` parsed by the program it names: `tabletist-cli`'s own
/// definition, or the desktop's.
/// `--version` and `--help` are answers, which clap gives as errors.
fn parses(command: &str) -> Result<(), clap::Error> {
    let words = words(command);
    let parsed = if words.first().map(String::as_str) == Some("tabletist-cli") {
        tabletist_cli::standalone::Cli::try_parse_from(&words).map(|_| ())
    } else {
        Cli::try_parse_from(&words).map(|_| ())
    };
    match parsed {
        Err(error)
            if matches!(
                error.kind(),
                clap::error::ErrorKind::DisplayVersion | clap::error::ErrorKind::DisplayHelp
            ) =>
        {
            Ok(())
        }
        parsed => parsed,
    }
}

/// The `tabletist` or `tabletist-cli` command in a shell line, run as
/// another user with `sudo -u NAME` or not: what a pipe gives it to read
/// and what it writes to are left off, outside quotes.
fn program_part(line: &str) -> Option<String> {
    let mut parts = vec![String::new()];
    let mut quote = None;
    for character in line.chars() {
        match (quote, character) {
            (None, '\'' | '"') => quote = Some(character),
            (Some(open), _) if character == open => quote = None,
            (None, '|') => {
                parts.push(String::new());
                continue;
            }
            (None, '>') => break,
            _ => {}
        }
        if let Some(part) = parts.last_mut() {
            part.push(character);
        }
    }
    parts
        .into_iter()
        .map(|part| as_itself(part.trim()).to_owned())
        .find(|part| part.starts_with("tabletist ") || part.starts_with("tabletist-cli "))
}

/// `part` without a leading `sudo -u NAME`.
fn as_itself(part: &str) -> &str {
    part.strip_prefix("sudo -u ")
        .and_then(|rest| rest.split_once(' '))
        .map_or(part, |(_, rest)| rest.trim_start())
}

#[test]
fn the_standalone_program_and_another_user_are_read() {
    let text = "```sh\n\
                sudo -u ci tabletist-cli --profile ci doctor\n\
                tabletist-cli --profile ci connections > out.json\n\
                tar xzf tabletist-cli-v1-x86_64-unknown-linux-gnu.tar.gz\n\
                ```\n";
    assert_eq!(
        commands_in(text),
        [
            "tabletist-cli --profile ci doctor",
            "tabletist-cli --profile ci connections"
        ]
    );
}

/// Splits a shell line as `sh` would for these examples: words, single
/// and double quotes, and nothing else.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    for character in line.chars() {
        match (quote, character) {
            (None, '\'' | '"') => {
                quote = Some(character);
                started = true;
            }
            (Some(open), _) if character == open => quote = None,
            (None, ' ') => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            _ => {
                word.push(character);
                started = true;
            }
        }
    }
    assert!(quote.is_none(), "an unclosed quote in {line}");
    if started {
        words.push(word);
    }
    words
}

/// Each command in the skill's `sh` blocks, its continued lines joined
/// and a here-document's redirection left off.
fn commands() -> Vec<String> {
    commands_in(SKILL)
}

/// `command` split at its here-document's `<<`, where it has one: not
/// one inside quotes, as SQL's shift is.
fn here_document(command: &str) -> Option<(&str, &str)> {
    let mut quote = None;
    for (at, c) in command.char_indices() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            (None, '<') if command[at..].starts_with("<<") => {
                return Some((&command[..at], &command[at + 2..]));
            }
            _ => {}
        }
    }
    None
}

/// `command` split at its input redirection from a file, `< file`: not
/// one inside quotes, as SQL's comparison is.
fn from_file(command: &str) -> Option<(&str, &str)> {
    let mut quote = None;
    for (at, c) in command.char_indices() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            (None, '<') => return Some((&command[..at], &command[at + 1..])),
            _ => {}
        }
    }
    None
}

#[test]
fn values_read_from_a_file_are_left_out() {
    let text = "```sh\n\
                tabletist run Bookshop q --params-stdin < month.json\n\
                tabletist query Bookshop \"SELECT 1 < 2\"\n\
                ```\n";
    assert_eq!(
        commands_in(text),
        [
            "tabletist run Bookshop q --params-stdin",
            "tabletist query Bookshop \"SELECT 1 < 2\""
        ]
    );
}

/// Each `tabletist` command in `text`'s `sh` blocks.
fn commands_in(text: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut in_block = false;
    // The word that ends the here-document being read, if one is.
    let mut in_document: Option<String> = None;
    let mut pending = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            in_block = line == "```sh";
            in_document = None;
            continue;
        }
        if !in_block {
            continue;
        }
        if let Some(end) = &in_document {
            if line == end {
                in_document = None;
            }
            continue;
        }
        let (line, continued) = match line.strip_suffix('\\') {
            Some(line) => (line.trim_end(), true),
            None => (line, false),
        };
        pending.push_str(line);
        pending.push(' ');
        if continued {
            continue;
        }
        let mut command = pending.trim().to_owned();
        pending.clear();
        if let Some((before, after)) = here_document(&command) {
            let end = after
                .trim()
                .trim_start_matches('-')
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim_matches(['\'', '"']);
            in_document = Some(end.to_owned());
            command = before.trim().to_owned();
        }
        // Values read from a file, `< month.json`: the shell's, not the
        // program's.
        if let Some((before, _)) = from_file(&command) {
            command = before.trim().to_owned();
        }
        if let Some(command) = program_part(&command) {
            commands.push(command);
        }
    }
    commands
}

#[test]
fn a_here_document_is_left_out_and_what_follows_it_is_read() {
    let text = "```sh\n\
                tabletist query Bookshop --stdin --format json <<'SQL'\n\
                SELECT 1\n\
                tabletist not-in-the-document\n\
                SQL\n\
                tabletist describe Bookshop orders\n\
                ```\n";
    assert_eq!(
        commands_in(text),
        [
            "tabletist query Bookshop --stdin --format json",
            "tabletist describe Bookshop orders"
        ]
    );
}

#[test]
fn a_shift_in_quoted_sql_is_no_here_document() {
    let text = "```sh\n\
                printf '%s\\n' 'SELECT 1 << 2' | tabletist query Bookshop --stdin\n\
                tabletist describe Bookshop orders\n\
                ```\n";
    assert_eq!(
        commands_in(text),
        [
            "tabletist query Bookshop --stdin",
            "tabletist describe Bookshop orders"
        ]
    );
}

#[test]
fn every_example_in_the_skill_parses() {
    let commands = commands();
    assert!(commands.len() >= 10, "{commands:?}");
    for command in &commands {
        if let Err(error) = parses(command) {
            panic!("{command}: {error}");
        }
    }
    // The commands it teaches are all there.
    for taught in [
        "doctor",
        "connections",
        "queries",
        "run",
        "search",
        "describe",
        "query",
        "propose",
        "proposal",
        "capabilities",
        "keys",
        "inspect",
        "ttl",
    ] {
        assert!(
            commands
                .iter()
                .any(|command| command.starts_with(&format!("tabletist {taught} "))),
            "{taught}"
        );
    }
}

#[test]
fn the_agent_instructions_name_commands_that_parse() {
    let (_, rest) = SKILL
        .split_once("<!-- agent-instructions:start -->")
        .unwrap();
    let (instructions, _) = rest.split_once("<!-- agent-instructions:end -->").unwrap();
    let mut found = 0;
    for span in instructions.split('`').skip(1).step_by(2) {
        let span = span.split_whitespace().collect::<Vec<_>>().join(" ");
        if !span.starts_with("tabletist ") {
            continue;
        }
        let filled = span
            .replace("<connection>", "Bookshop")
            .replace("<text>", "orders")
            .replace("<table>", "orders")
            .replace("<query>", "monthly_revenue")
            .replace("<token>", "pub_7Qx2mT9a")
            .replace("<json array>", "[1]")
            .replace("<id>", "prop_0123456789abcdef0123456789abcdef");
        if let Err(error) = Cli::try_parse_from(words(&filled)) {
            panic!("{span}: {error}");
        }
        found += 1;
    }
    assert_eq!(found, 12);
}

#[test]
fn the_skills_exit_codes_are_the_programs() {
    let taught: Vec<u8> = SKILL
        .lines()
        .filter_map(|line| line.strip_prefix("| "))
        .filter_map(|line| line.split(" |").next()?.parse().ok())
        .collect();
    let codes: Vec<u8> = tabletist::cli::exit::ALL
        .iter()
        .map(|(code, _)| *code)
        .collect();
    assert_eq!(taught, codes);
}

#[test]
fn the_front_matter_is_an_agent_skill() {
    let (front, _) = SKILL
        .strip_prefix("---\n")
        .unwrap()
        .split_once("\n---\n")
        .unwrap();
    let field = |name: &str| {
        front
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}: ")))
            .unwrap()
    };
    // The name is the folder's, in lowercase letters and hyphens.
    assert_eq!(field("name"), "tabletist");
    let description = field("description");
    assert!((1..=1024).contains(&description.len()));
    for word in ["Use it", "tabletist"] {
        assert!(description.contains(word), "{word}");
    }
}

#[test]
fn every_example_on_the_website_parses() {
    for (page, text) in PAGES {
        for command in commands_in(text) {
            if let Err(error) = parses(&command) {
                panic!("{page}: {command}: {error}");
            }
        }
    }
    assert!(commands_in(PAGES[0].1).len() >= 30);
}

/// Every standalone example names its profile, as the program requires,
/// and the standalone page shows both programs.
#[test]
fn every_standalone_example_names_a_profile() {
    let mut standalone = 0;
    for (page, text) in PAGES
        .iter()
        .map(|(page, text)| (*page, *text))
        .chain([("SKILL.md", SKILL)])
    {
        for command in commands_in(text) {
            let words = words(&command);
            let is_standalone =
                words[0] == "tabletist-cli" || words.iter().any(|word| word == "--standalone");
            // What needs no profile: the version, help and completions.
            let profileless = words.iter().any(|word| {
                matches!(
                    word.as_str(),
                    "--version" | "--help" | "help" | "completions"
                )
            });
            if is_standalone && !profileless {
                assert!(
                    words.windows(2).any(|pair| pair[0] == "--profile"),
                    "{page}: {command}"
                );
                standalone += 1;
            }
        }
    }
    assert!(standalone >= 12, "{standalone}");
}

/// The page's Windows examples run the program by its path, which has a
/// space: what follows it parses, and names a profile, as anywhere else.
#[test]
fn every_windows_example_parses() {
    let page = PAGES[4].1;
    let mut read = 0;
    for line in page.lines() {
        let Some((_, arguments)) = line.split_once("tabletist-cli.exe\" ") else {
            continue;
        };
        let arguments = arguments.trim_end_matches('`');
        parses(&format!("tabletist-cli {arguments}"))
            .unwrap_or_else(|error| panic!("{line}: {error}"));
        assert!(
            arguments == "--version" || arguments.starts_with("--profile ci "),
            "{line}"
        );
        read += 1;
    }
    assert!(read >= 3, "{read}");
    // The check as the workload is written for PowerShell, so that is what
    // the workload's console runs.
    assert!(page.contains("`runas /user:ci powershell.exe`"));
    assert!(!page.contains("/user:ci cmd"));
}

/// The page's Windows recipe makes each folder with `New-Held`, which takes
/// no name that is there, and lays everything out in one block, so that
/// nothing after a refused folder runs. The native tests run both.
#[test]
fn the_windows_recipe_takes_over_no_folder() {
    let blocks: Vec<&str> = PAGES[4]
        .1
        .split("```powershell\n")
        .skip(1)
        .map(|block| block.split_once("```").unwrap().0)
        .collect();
    let one = |marker: &str| {
        let found: Vec<&&str> = blocks.iter().filter(|b| b.contains(marker)).collect();
        assert_eq!(found.len(), 1, "{marker}");
        *found[0]
    };
    let helper = one("function New-Held");
    assert!(helper.contains("CreateDirectoryW(folder, ref security)"));
    assert!(helper.contains("$code -eq 183") && helper.contains("$code -ne 0"));
    // Windows PowerShell 5.1 reads `::New(` of any type, in any case, as its
    // constructor, and finds no method of the name.
    assert!(helper.contains("public static int CreateExclusive(string folder, string sddl)"));
    assert!(helper.contains("[TabletistFolder]::CreateExclusive($folder, $sddl)"));
    for block in &blocks {
        let block = block.to_lowercase();
        assert!(
            !block.contains("]::new(") && !block.contains(" new(string"),
            "{block}"
        );
    }
    let layout = one("New-Held $top $users");
    assert!(layout.starts_with("& {\n") && layout.ends_with("\n}\n"));
    assert!(layout.contains("$ErrorActionPreference = 'Stop'"));
    for text in [helper, layout] {
        for loose in [
            "Test-Path",
            "New-Item",
            "mkdir",
            "]::CreateDirectory",
            "Remove-Item",
        ] {
            assert!(!text.contains(loose), "{loose}");
        }
    }
}

/// The macOS recipe's `sed`, run as it is written over the profile the page
/// shows: the snapshot's path is the one the recipe installs it to, the
/// workload's uid is in, and nothing else changes.
#[cfg(unix)]
#[test]
fn the_macos_recipe_points_the_profile_at_the_snapshot() {
    const ROOT: &str = "/Library/Application Support/Tabletist/Standalone";
    let page = PAGES[4].1;
    let recipe = page
        .split("```sh\n")
        .skip(1)
        .map(|block| block.split_once("```").unwrap().0)
        .find(|block| block.contains(&format!("ROOT=\"{ROOT}\"\n")))
        .unwrap();
    assert!(
        recipe.contains("\"$ROOT/snapshots/shop.sqlite3.new\" \"$ROOT/snapshots/shop.sqlite3\"")
    );
    let start = recipe.find("sed -e ").unwrap();
    let end = start + recipe[start..].find("ci.toml.ready\n").unwrap() + "ci.toml.ready".len();
    let profile = page
        .split("```toml\n")
        .find(|block| block.starts_with("# /etc/tabletist/standalone/profiles/ci.toml"))
        .unwrap()
        .split_once("```")
        .unwrap()
        .0;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ci.toml"), profile).unwrap();
    let ran = std::process::Command::new("sh")
        .args(["-euc", &recipe[start..end]])
        .env("ROOT", ROOT)
        .env("CI_UID", "502")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(ran.status.success(), "{ran:?}");
    let ready = std::fs::read_to_string(dir.path().join("ci.toml.ready")).unwrap();
    let changed: Vec<&str> = profile
        .lines()
        .zip(ready.lines())
        .filter(|(was, now)| was != now)
        .map(|(_, now)| now.split(" # ").next().unwrap().trim_end())
        .collect();
    let path = format!("path = \"{ROOT}/snapshots/shop.sqlite3\"");
    assert_eq!(changed, ["allowed_uids = [502]", path.as_str()]);
    assert_eq!(ready.lines().count(), profile.lines().count());
}

/// The page and the skill name each system's fixed places, this one's as
/// the program has them.
#[test]
fn the_places_are_said_for_every_system() {
    let page = PAGES[4].1;
    for place in [
        "/etc/tabletist/standalone",
        "/etc/tabletist/managed.toml",
        "/var/lib/tabletist/standalone/audit",
        "/Library/Application Support/Tabletist/Standalone",
        "/Library/Application Support/Tabletist/managed.toml",
        "C:\\ProgramData\\Tabletist\\Standalone",
    ] {
        assert!(page.contains(place), "the page: {place}");
    }
    for folder in [
        "/etc/tabletist/",
        "/var/lib/tabletist/",
        "/Library/Application Support/Tabletist/",
        "C:\\ProgramData\\Tabletist\\",
    ] {
        assert!(flat(SKILL).contains(folder), "the skill: {folder}");
    }
    // The program's help names this system's root, and no other's.
    let help = tabletist_cli::standalone::after_help();
    assert!(names_the_root_of(std::env::consts::OS, &help), "{help}");
}

/// Whether `help` names the standalone root of `os` and no other system's.
fn names_the_root_of(os: &str, help: &str) -> bool {
    let roots = [
        ("macos", "/Library/Application Support/Tabletist/Standalone"),
        ("windows", ":\\ProgramData\\Tabletist\\Standalone"),
        // Linux's, and what a system without standalone mode says.
        ("linux", "/etc/tabletist/standalone"),
    ];
    let own = match os {
        "macos" | "windows" => os,
        _ => "linux",
    };
    roots
        .iter()
        .all(|(system, root)| help.contains(root) == (*system == own))
}

#[test]
fn help_that_names_another_systems_root_is_told() {
    let linux = "provisioned under /etc/tabletist/standalone, and";
    let macos = "provisioned under /Library/Application Support/Tabletist/Standalone, and";
    let windows = "provisioned under D:\\ProgramData\\Tabletist\\Standalone, and";
    for (os, own) in [("linux", linux), ("macos", macos), ("windows", windows)] {
        for help in [linux, macos, windows] {
            assert_eq!(names_the_root_of(os, help), help == own, "{os}: {help}");
        }
        assert!(!names_the_root_of(os, "no root"), "{os}");
        assert!(!names_the_root_of(
            os,
            &format!("{linux} {macos} {windows}")
        ));
    }
}

/// The pages that say how to install the archive.
const INSTALLS: [(&str, &str); 2] = [
    ("standalone-command-line", PAGES[4].1),
    (
        "README-CLI.md",
        include_str!("../packaging/cli/README-CLI.md"),
    ),
];

/// The shell steps that install this system's archive are run as they are
/// written, with an archive made here and a `sudo` that only writes down
/// what it is asked: a wrong checksum, or none, installs and unpacks
/// nothing.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn nothing_is_installed_from_an_archive_whose_checksum_differs() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let check = if cfg!(target_os = "macos") {
        "shasum -a 256 --check"
    } else {
        "sha256sum --check"
    };
    for (page, text) in INSTALLS {
        let steps: Vec<&str> = text
            .split("```sh\n")
            .skip(1)
            .map(|block| block.split_once("```").unwrap().0)
            .filter(|block| block.contains(check))
            .collect();
        assert_eq!(steps.len(), 1, "{page}");
        let target = steps[0]
            .lines()
            .find_map(|line| line.strip_prefix("TARGET="))
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap();
        let name = format!("tabletist-cli-vX.Y.Z-{target}");
        for (case, installs) in [
            ("right", true),
            ("wrong", false),
            ("unlisted", false),
            ("near miss", false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let at = |name: &str| dir.path().join(name);
            let run = |program: &str, words: &[&str]| {
                let output = Command::new(program)
                    .args(words)
                    .current_dir(dir.path())
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{program} {words:?}: {output:?}");
                String::from_utf8(output.stdout).unwrap()
            };
            std::fs::create_dir_all(at("bin")).unwrap();
            for (program, script) in [
                ("sudo", "#!/bin/sh\necho \"$@\" >> asked\n"),
                ("tabletist-cli", "#!/bin/sh\necho started >> asked\n"),
            ] {
                let program = at("bin").join(program);
                std::fs::write(&program, script).unwrap();
                std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            std::fs::create_dir(at(&name)).unwrap();
            std::fs::write(at(&name).join("tabletist-cli"), "a program").unwrap();
            let archive = format!("{name}.tar.gz");
            run("tar", &["czf", &archive, &name]);
            std::fs::remove_dir_all(at(&name)).unwrap();
            let sums = |file: &str| {
                if cfg!(target_os = "macos") {
                    run("shasum", &["-a", "256", file])
                } else {
                    run("sha256sum", &[file])
                }
            };
            // Another file of the release is there too, and right.
            std::fs::write(at("other.tar.gz"), "another").unwrap();
            let mut listed = sums("other.tar.gz");
            match case {
                "right" => listed.push_str(&sums(&archive)),
                "wrong" => listed.push_str(&format!("{}  {archive}\n", "0".repeat(64))),
                // Listed, there and right, under a name that is this one's
                // where a dot stands for any character.
                "near miss" => {
                    let near = archive.replace('.', "-");
                    std::fs::write(at(&near), "a third").unwrap();
                    listed.push_str(&sums(&near));
                }
                _ => {}
            }
            std::fs::write(at("checksums.txt"), listed).unwrap();

            let path = std::env::var("PATH").unwrap();
            let output = Command::new("bash")
                .args(["-c", steps[0]])
                .current_dir(dir.path())
                .env("PATH", format!("{}:{path}", at("bin").display()))
                .output()
                .unwrap();
            let asked = std::fs::read_to_string(at("asked")).unwrap_or_default();
            assert_eq!(
                output.status.success(),
                installs,
                "{page} {case}: {output:?}"
            );
            assert_eq!(at(&name).exists(), installs, "{page} {case}");
            assert_eq!(
                asked.contains("install -m 0755"),
                installs,
                "{page} {case}: {asked}"
            );
            assert_eq!(
                asked.contains("started"),
                installs,
                "{page} {case}: {asked}"
            );
        }
    }
}

/// Windows' step is one block that stops at the first error, so nothing
/// after the checksum's refusal runs, pasted at a prompt too.
#[test]
fn the_windows_install_is_one_block_that_stops() {
    for (page, text) in INSTALLS {
        let steps: Vec<String> = text
            .replace("\r\n", "\n")
            .split("```powershell\n")
            .skip(1)
            .map(|block| block.split_once("```").unwrap().0.to_owned())
            .filter(|block| block.contains("Get-FileHash"))
            .collect();
        assert_eq!(steps.len(), 1, "{page}");
        let step = &steps[0];
        assert!(step.starts_with("& {\n    $ErrorActionPreference = 'Stop'\n"));
        assert!(step.ends_with("\n}\n"), "{page}");
        let place = |part: &str| step.find(part).unwrap();
        assert!(place("throw 'the checksum differs'") < place("Expand-Archive"));
        assert!(place("Expand-Archive") < place("Copy-Item"));
    }
}

/// The website's example profile serves `shop` published: its queries
/// alone. No standalone example asks it for SQL of its own or its
/// catalogue, which would be refused with `operations_only`.
#[test]
fn no_standalone_example_asks_a_published_connection_for_more_than_its_queries() {
    let mut checked = 0;
    for (page, text) in PAGES
        .iter()
        .map(|(page, text)| (*page, *text))
        .chain([("SKILL.md", SKILL)])
    {
        for command in commands_in(text) {
            let words = words(&command);
            if !(words[0] == "tabletist-cli" || words.iter().any(|word| word == "--standalone")) {
                continue;
            }
            for (at, word) in words.iter().enumerate() {
                if ["query", "tables", "describe", "search", "schemas"].contains(&word.as_str()) {
                    assert_ne!(
                        words.get(at + 1).map(String::as_str),
                        Some("shop"),
                        "{page}: {command}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked >= 4, "{checked}");
}

/// The skill's standalone section, as spec §13 has it: a provisioned
/// profile is used as it is, never as a way around a refusal, and its
/// files are never read.
#[test]
fn the_skill_uses_a_profile_only_as_provisioned() {
    let (_, section) = SKILL
        .split_once("## Without the app: a provisioned profile")
        .unwrap();
    let (section, _) = section.split_once("## Exit codes").unwrap();
    for taught in [
        "tabletist-cli --profile",
        "tabletist --standalone --profile",
        "Never switch to `tabletist-cli` or `--standalone` to get around a refusal",
        "Tabletist not running",
        "Treat a profile's refusal as final",
        "Never read, copy or edit a profile, a password file",
        "Never run it with `sudo` or elevated to get past a refusal",
        "not_in_standalone",
        "chose it for this task and told you the profile's name",
        "`doctor` included",
        "Never guess a name",
        "not that you may use them",
        "operations_only",
    ] {
        assert!(flat(section).contains(&flat(taught)), "{taught}");
    }
    // A ready `doctor` is never permission to use a profile.
    assert!(!flat(section).contains("doctor` shows it ready"));
    // The instructions Settings copies stay the app's.
    let (_, rest) = SKILL
        .split_once("<!-- agent-instructions:start -->")
        .unwrap();
    let (instructions, _) = rest.split_once("<!-- agent-instructions:end -->").unwrap();
    assert!(!instructions.contains("standalone"));
    assert!(!instructions.contains("tabletist-cli"));
}

#[test]
fn the_command_line_page_quotes_the_agent_instructions_as_they_are() {
    let (_, rest) = SKILL
        .split_once("<!-- agent-instructions:start -->\n")
        .unwrap();
    let (instructions, _) = rest.split_once("<!-- agent-instructions:end -->").unwrap();
    assert!(
        PAGES[0].1.contains(&format!("```md\n{instructions}```")),
        "command-line.md's For coding agents quotes another text"
    );
}

#[test]
fn the_skill_puts_published_queries_first_and_respects_their_refusals() {
    let (workflow, _) = SKILL.split_once("## Exit codes").unwrap();
    // Published queries come before the connection's own SQL.
    let queries = workflow.find("tabletist queries").unwrap();
    let search = workflow.find("tabletist search").unwrap();
    assert!(queries < search, "queries are taught first");
    for taught in [
        "capabilities.queries",
        "--publication",
        "--params-stdin",
        "operations_only",
        "query_changed",
        "ask the person",
    ] {
        assert!(workflow.contains(taught), "{taught}");
    }
    // A query is read before it is run.
    let read = workflow
        .find("tabletist queries \"Bookshop · production\" monthly_revenue")
        .unwrap();
    let run = workflow.find("tabletist run").unwrap();
    assert!(read < run);
}

/// An agent may look at the service, and changes nothing of it unasked: a
/// command that is new here has to be named there.
#[test]
fn the_skill_leaves_the_service_to_the_person() {
    use clap::CommandFactory;
    let at = SKILL.find("The background service and its start").unwrap();
    let rule = flat(SKILL[at..].split_once("\n\n").unwrap().0);
    let program = Cli::command();
    let service = program.find_subcommand("service").unwrap();
    for command in service.get_subcommands().map(clap::Command::get_name) {
        let named = rule.contains(&format!("`{command}`"));
        assert_eq!(named, command != "status", "{command}");
    }
    assert!(rule.contains("unless the person asked for that very action"));
    for taught in [
        "`doctor` and `tabletist service status --format json` only read",
        "`state` in `service status`, and `service.state` in `doctor`",
        "`readiness`, in `doctor` alone",
        "`null` means that it was not checked",
    ] {
        assert!(flat(SKILL).contains(taught), "{taught}");
    }
}

/// Proposing is taught as spec §14 has it: read first, values on
/// standard input, nothing written until the person approves, a status
/// asked for and never resent, and a refusal taken as the answer.
#[test]
fn the_skill_proposes_only_what_was_asked_and_never_resends() {
    let (_, proposing) = SKILL.split_once("## Proposing a change").unwrap();
    let (proposing, _) = proposing.split_once("## Workflow").unwrap();
    for taught in [
        "Propose only what the person asked",
        "Read first",
        "--json-stdin",
        "--sql-stdin",
        "--stdin",
        "Nothing has been written. A person must approve it in Tabletist.",
        "tabletist proposal",
        "Never in a loop",
        "uncertain",
        "Never propose it again",
        "unknown_proposal",
        "never send the change again",
        "stale",
        "propose anew only if the person still wants it",
        "proposals_off",
        "never look for another way to write",
        "invalid_statement",
        "side_effects",
        "The statement itself never runs",
    ] {
        assert!(flat(proposing).contains(&flat(taught)), "{taught}");
    }
    // The pending note is the program's own.
    assert!(flat(proposing).contains(tabletist::cli::output::NOTHING_WRITTEN));
    // Each status the program can read is in the table.
    for status in tabletist_access::proposals::Status::ALL {
        assert!(
            proposing.contains(&format!("`{}`", status.key())),
            "{}",
            status.key()
        );
    }
}

/// A proposal whose answer never came may be waiting and is not sent
/// again: the program, the skill, the instructions an agent is given and
/// the website all say so. The skill repeats no status check either.
#[test]
fn a_proposal_whose_answer_was_lost_is_never_sent_again() {
    let (_, proposing) = SKILL.split_once("## Proposing a change").unwrap();
    let (proposing, _) = proposing.split_once("## Workflow").unwrap();
    let (_, lost) = proposing
        .split_once("If `propose` ends without its answer")
        .unwrap();
    let (_, instructions) = SKILL
        .split_once("<!-- agent-instructions:start -->")
        .unwrap();
    let page = include_str!("../docs/src/content/docs/proposed-changes.md");
    let (_, page) = page.split_once("### When the answer is lost").unwrap();
    let (page, _) = page.split_once("\n## ").unwrap();
    let said = tabletist::cli::unanswered(true, "It broke");
    for (place, text) in [
        ("program", said.as_str()),
        ("skill", lost),
        ("instructions", instructions),
        ("website", page),
    ] {
        let text = flat(text);
        for critical in ["may already be waiting", "Do not send it again"] {
            assert!(text.contains(critical), "{place}: {critical}");
        }
    }
    for (place, text) in [("skill", lost), ("website", page)] {
        assert!(text.contains("not `uncertain`"), "{place}");
    }
    assert!(flat(lost).contains("Do not repeat it"));
}

/// Redis keys are taught as the spec has it: what may be read first, an
/// empty page is not the end, and a refusal is no reason to look around.
#[test]
fn the_skill_reads_redis_keys_to_the_end_and_never_around_a_refusal() {
    let at = SKILL.find("## Reading Redis keys").unwrap();
    let section = &SKILL[at..];
    let section = &section[..section[3..].find("\n## ").unwrap() + 3];
    let (may, list) = (
        section.find("tabletist capabilities").unwrap(),
        section.find("tabletist keys").unwrap(),
    );
    assert!(may < list, "what may be read comes first");
    for taught in [
        "Go on with the `continuation` while `complete` is `false`.",
        "never say there are no keys before `complete` is `true`",
        "`unknown_continuation` (exit 4) means start the listing again",
        "says nothing of whether it exists",
        "Do not try names near it, a wider pattern or another connection",
        "`queries` lists the person's published queries",
    ] {
        assert!(flat(section).contains(&flat(taught)), "{taught}");
    }
}

/// `text` with every run of white space one space: a phrase found whatever
/// line it was wrapped at.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
