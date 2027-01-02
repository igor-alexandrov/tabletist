//! ClickHouse's tokens, as its own lexer cuts them: what the splitter, the
//! highlighter and the checker all read.

use std::collections::HashMap;

use super::super::{
    Token, TokenKind, block_comment_end, find, is_keyword, is_space, line_end, quoted_end, scan,
};
use crate::Dialect;

/// Splits `text` into tokens that cover it end to end.
pub(in crate::sql) fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens: Vec<Token> = Vec::new();
    // The last token that is neither space nor comment: what a dot or a
    // digit after it means depends on it.
    let mut before = Before::Other;
    let mut heredocs = Heredocs { text, last: None };
    let mut at = 0;
    while at < text.len() {
        let (kind, end) = next(text, at, before, &mut heredocs);
        // A hard assert: an arm that stopped short would loop forever.
        assert!(end > at && text.is_char_boundary(end));
        before = match kind {
            TokenKind::Whitespace | TokenKind::Comment => before,
            TokenKind::Keyword
            | TokenKind::Identifier
            | TokenKind::QuotedIdentifier
            | TokenKind::Number => Before::Value,
            TokenKind::Punctuation | TokenKind::Operator => match &text[at..end] {
                "." => Before::Dot,
                ")" | "]" => Before::Value,
                _ => Before::Other,
            },
            TokenKind::String | TokenKind::ExecutableComment | TokenKind::Semicolon => {
                Before::Other
            }
        };
        tokens.push(Token {
            kind,
            range: at..end,
        });
        at = end;
    }
    tokens
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Before {
    /// What a dot reads a part of.
    Value,
    Dot,
    Other,
}

const OPERATORS: [&str; 9] = ["<=>", "->", "::", "<=", "<>", ">=", "==", "!=", "||"];

fn next(
    text: &str,
    start: usize,
    before: Before,
    heredocs: &mut Heredocs<'_>,
) -> (TokenKind, usize) {
    let bytes = text.as_bytes();
    let peek = |offset: usize| bytes.get(start + offset).copied();
    // Asked for only where a comment starts: a line may be the whole text.
    let comment = || {
        (
            TokenKind::Comment,
            line_end(Dialect::ClickHouse, bytes, start),
        )
    };
    match bytes[start] {
        byte if is_space(byte) => (TokenKind::Whitespace, scan(bytes, start, is_space)),
        b'-' if peek(1) == Some(b'-') => comment(),
        b'/' if peek(1) == Some(b'/') => comment(),
        // Before anything else a `#` is an error there.
        b'#' if matches!(peek(1), Some(b' ' | b'!')) => comment(),
        b'/' if peek(1) == Some(b'*') => {
            (TokenKind::Comment, block_comment_end(bytes, start, true))
        }
        b'\'' => (TokenKind::String, quoted_end(bytes, start, b'\'', true)),
        quote @ (b'"' | b'`') => (
            TokenKind::QuotedIdentifier,
            quoted_end(bytes, start, quote, true),
        ),
        // `$tag$ ... $tag$` where its end is there. Else a name.
        b'$' => match heredocs.end(start) {
            Some(end) => (TokenKind::String, end),
            None => (TokenKind::Identifier, scan(bytes, start, is_word)),
        },
        // `t.1.2` is two parts, and not the number 1.2.
        b'0'..=b'9' if before == Before::Dot => (
            TokenKind::Number,
            scan(bytes, start, |byte| byte.is_ascii_digit()),
        ),
        b'0'..=b'9' => (TokenKind::Number, number_end(bytes, start)),
        b'.' if before != Before::Value && peek(1).is_some_and(|byte| byte.is_ascii_digit()) => {
            (TokenKind::Number, number_end(bytes, start))
        }
        b';' => (TokenKind::Semicolon, start + 1),
        byte if is_word(byte) => {
            let end = scan(bytes, start, is_word);
            let kind = if is_keyword(Dialect::ClickHouse, &text[start..end]) {
                TokenKind::Keyword
            } else {
                TokenKind::Identifier
            };
            (kind, end)
        }
        b'+' | b'-' | b'*' | b'/' | b'<' | b'>' | b'=' | b'~' | b'!' | b'@' | b'#' | b'%'
        | b'^' | b'&' | b'|' | b'?' | b':' => {
            let long = OPERATORS
                .iter()
                .find(|operator| text[start..].starts_with(**operator));
            (
                TokenKind::Operator,
                start + long.map_or(1, |operator| operator.len()),
            )
        }
        _ => {
            // One whole character, however many bytes.
            let width = text[start..].chars().next().map_or(1, char::len_utf8);
            (TokenKind::Punctuation, start + width)
        }
    }
}

/// Bytes past ASCII among them, which the server takes in no bare name: a
/// piece for the highlighter, and refused by the checker.
fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || byte >= 0x80
}

/// Where the `$tag$`s of a text stand. Looked for once: a text of tags
/// none of which is closed is not searched to its end for each.
struct Heredocs<'a> {
    text: &'a str,
    last: Option<HashMap<&'a [u8], usize>>,
}

impl Heredocs<'_> {
    /// The end of the `$tag$ ... $tag$` at `start`, where it has one.
    fn end(&mut self, start: usize) -> Option<usize> {
        let bytes = self.text.as_bytes();
        let body = tag_end(bytes, start)?;
        let tag = &bytes[start..body];
        let last = self.last.get_or_insert_with(|| {
            let dollars = (0..bytes.len()).filter(|&at| bytes[at] == b'$');
            dollars
                .filter_map(|at| Some((&bytes[at..tag_end(bytes, at)?], at)))
                .collect()
        });
        if *last.get(tag)? < body {
            return None;
        }
        Some(find(bytes, body, tag)? + tag.len())
    }
}

/// The end of the `$tag$` at `start`. It may start with a digit, unlike
/// PostgreSQL's.
fn tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let end = scan(bytes, start + 1, |byte| {
        byte.is_ascii_alphanumeric() || byte == b'_'
    });
    (bytes.get(end) == Some(&b'$')).then_some(end + 1)
}

/// What the string token `written` holds, where it is a heredoc.
pub(super) fn heredoc(written: &str) -> Option<&str> {
    if !written.starts_with('$') {
        return None;
    }
    let tag = tag_end(written.as_bytes(), 0)?;
    written.get(tag..written.len().checked_sub(tag)?)
}

/// `1_000`, `1.5e-3`, `.5`, `0xff`, `0b11`.
fn number_end(bytes: &[u8], start: usize) -> usize {
    let digits = |from| scan(bytes, from, |byte| byte.is_ascii_digit() || byte == b'_');
    match (bytes[start], bytes.get(start + 1)) {
        (b'0', Some(b'x' | b'X')) => {
            return scan(bytes, start + 2, |byte| {
                byte.is_ascii_hexdigit() || byte == b'_'
            });
        }
        (b'0', Some(b'b' | b'B')) => {
            return scan(bytes, start + 2, |byte| matches!(byte, b'0' | b'1' | b'_'));
        }
        _ => {}
    }
    let mut at = digits(start);
    if bytes.get(at) == Some(&b'.') {
        at = digits(at + 1);
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(at + 1), Some(b'+' | b'-')));
        if bytes.get(at + 1 + sign).is_some_and(u8::is_ascii_digit) {
            at = digits(at + 1 + sign);
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use crate::Dialect;
    use crate::sql::{statements, tokenize};

    #[test]
    fn the_splitter_cuts_where_the_server_does() {
        let split = |script| -> Vec<String> {
            statements(Dialect::ClickHouse, script)
                .into_iter()
                .map(|statement| statement.text)
                .collect()
        };
        assert_eq!(
            split("SELECT 1 // a; b\n; SELECT $x$;$x$; SELECT 2 # ;\n; SELECT 3 /* ; /* ; */ ; */"),
            [
                "SELECT 1 // a; b",
                "SELECT $x$;$x$",
                "SELECT 2 # ;",
                "SELECT 3 /* ; /* ; */ ; */"
            ]
        );
        // A `#` before anything else, and a tag with no end, hide no `;`.
        assert_eq!(split("SELECT #a; SELECT $a$b; SELECT 3").len(), 3);
    }

    /// On one line, where each piece could look to the end of the text.
    #[test]
    fn a_long_line_is_cut_in_little_time() {
        let tags: String = (0..60_000).map(|at| format!("$t{at}$ ")).collect();
        let started = std::time::Instant::now();
        for text in [
            "a ".repeat(500_000),
            "$a$b ".repeat(200_000),
            "$a$ b $a$ ".repeat(100_000),
            "$".repeat(1_000_000),
            "#a ".repeat(300_000),
            "/ - ".repeat(250_000),
            tags,
        ] {
            let tokens = tokenize(Dialect::ClickHouse, &text);
            assert_eq!(tokens.last().unwrap().range.end, text.len());
        }
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    }
}
