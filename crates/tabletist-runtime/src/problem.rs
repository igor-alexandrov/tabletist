//! Why a TOML file's text could not be read, in words that repeat none of
//! its values: the connections file, the administrator's policy and a
//! standalone profile say their problems this way.

/// Why a file's text could not be read: the line, where the parser gives
/// one, and what is wrong there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: Option<usize>,
    pub what: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.what),
            None => f.write_str(&self.what),
        }
    }
}

/// The line `offset` is on in `text`, counted from 1.
pub fn line_of(text: &str, offset: usize) -> usize {
    let before = &text.as_bytes()[..offset.min(text.len())];
    before.iter().filter(|byte| **byte == b'\n').count() + 1
}

/// The parser's word for what is wrong, without the value it quotes: a
/// problem is logged and shown, and a person may have written a password
/// where the file asks how the password is kept (`password = "hunter2"`).
/// The line says where to look. A key's name is no value, and stays.
pub fn without_values(message: &str) -> String {
    let said = if message.starts_with("unknown variant ") || message.starts_with("invalid value: ")
    {
        "a value the key cannot have"
    } else if message.starts_with("invalid type: ") {
        "a value of the wrong kind"
    } else {
        return message.to_owned();
    };
    // The last one: a value may hold the same words.
    match message.rsplit_once(", expected ") {
        Some((_, expected)) => format!("{said}, expected {expected}"),
        None => said.to_owned(),
    }
}
