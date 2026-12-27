//! The transcript both programs give on every system: what is asked, and
//! how the answers are written down.

use std::process::Output;

use crate::jail::{Program, untimed};

/// The answers as they must be.
pub const EXPECTED: &str = include_str!("../fixtures/standalone-transcript.txt");

/// The asks whose answers both programs must give byte for byte: what the
/// transcript at `tests/fixtures/standalone-transcript.txt` holds.
const ASKS: &[&[&str]] = &[
    &["connections", "--format", "json"],
    &["connections", "--format", "table"],
    &["capabilities", "shop", "--format", "json"],
    &["capabilities", "reports", "--format", "json"],
    &["schemas", "shop", "--format", "json"],
    &["tables", "shop", "--format", "json"],
    &["tables", "shop", "--format", "csv"],
    &["describe", "shop", "books", "--format", "json"],
    &["describe", "shop", "--guidance", "--format", "json"],
    &["search", "shop", "title", "--format", "json"],
    &[
        "search",
        "shop",
        "cover",
        "--descriptions",
        "--format",
        "json",
    ],
    &[
        "query",
        "shop",
        "SELECT id, title FROM books ORDER BY id",
        "--limit",
        "3",
        "--format",
        "json",
    ],
    &[
        "query",
        "shop",
        "SELECT id, title FROM books ORDER BY id",
        "--format",
        "jsonl",
    ],
    &[
        "query",
        "shop",
        "SELECT id, title FROM books ORDER BY id",
        "--format",
        "csv",
    ],
    &[
        "query",
        "shop",
        "SELECT id, title FROM books ORDER BY id",
        "--limit",
        "5",
        "--format",
        "table",
    ],
    &[
        "query",
        "shop",
        "SELECT title FROM books WHERE id = ?",
        "--params",
        "[2]",
        "--format",
        "json",
    ],
    &[
        "query",
        "shop",
        "SELECT * FROM customers",
        "--format",
        "json",
    ],
    &[
        "query",
        "shop",
        "SELECT * FROM customers",
        "--format",
        "table",
    ],
    &["queries", "shop", "--format", "json"],
    &["queries", "reports", "--format", "json"],
    &["queries", "reports", "titles", "--format", "json"],
    &["run", "reports", "titles", "--format", "json"],
    &[
        "run",
        "reports",
        "titles",
        "--revision",
        "1",
        "--format",
        "json",
    ],
    &[
        "run",
        "shop",
        "books_by_author",
        "--param",
        "author=1",
        "--format",
        "json",
    ],
    &[
        "run",
        "shop",
        "books_by_author",
        "--params-json",
        r#"{"author": 2}"#,
        "--format",
        "csv",
    ],
    &[
        "run",
        "shop",
        "books_by_author",
        "--param",
        "1",
        "--format",
        "json",
    ],
    &["tables", "reports", "--format", "json"],
    &["tables", "archive", "--format", "json"],
    &["propose", "shop", "--json-stdin", "--format", "table"],
];

/// The program's own name, where an answer says it: the start of a note
/// and a command it names. Nothing else is set aside.
fn unnamed(program: Program, text: &str) -> String {
    let name = program
        .binary()
        // Without Windows' `.exe`, which no answer says.
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    text.lines()
        .map(|line| {
            let line = line
                .strip_prefix(&format!("{name}: "))
                .map_or_else(|| line.to_owned(), |rest| format!("<program>: {rest}"));
            line.replace(&format!("`{name} "), "`<program> ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The transcript `program` gives, each ask answered by `run`.
pub fn given(program: Program, run: impl Fn(&[&str]) -> Output) -> String {
    // One entry an ask, a blank line between two, and one newline at the
    // end: no blank line or trailing space for `git diff --check` to find.
    let entries: Vec<String> = ASKS
        .iter()
        .map(|ask| {
            let output = run(ask);
            let entry = format!(
                "$ {}\nexit {}\n--- stdout\n{}\n--- stderr\n{}",
                ask.join(" "),
                output
                    .status
                    .code()
                    .map_or("signal".into(), |code| code.to_string()),
                unnamed(program, &untimed(&output.stdout)),
                unnamed(program, &String::from_utf8_lossy(&output.stderr)),
            );
            entry
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n")
                .trim_end()
                .to_owned()
        })
        .collect();
    entries.join("\n\n") + "\n"
}
