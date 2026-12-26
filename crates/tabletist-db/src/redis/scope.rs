//! Which keys programs may reach: literal prefixes of bytes, a caller's
//! pattern matched here and never sent, and the keys an authorized scope
//! admitted. Everything is compared byte by byte: no case folding, no
//! Unicode normalization, and no character of a prefix is special.
//!
//! Every list of prefixes holds at most [`MAX_PREFIXES`], none inside
//! another: one a person wrote, one the record keeps, and one that two
//! lists have in common. Two lists that have more in common than that
//! have no list in common at all, so nothing is authorized by it.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

/// The most bytes of a prefix.
pub const MAX_PREFIX_BYTES: usize = 256;

/// The most prefixes of a list.
pub const MAX_PREFIXES: usize = 32;

/// The most bytes of a caller's pattern.
pub const MAX_PATTERN_BYTES: usize = 512;

/// One authorized prefix: its literal bytes, never empty.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub struct Prefix(Vec<u8>);

/// A prefix as the files and the record write it: text where it is UTF-8,
/// `{ base64 = "…" }` where it is not. Each prefix has one spelling.
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum Written {
    Text(String),
    Bytes(Base64),
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Base64 {
    base64: String,
}

/// Why a prefix, or a list of them, was not taken. Never what it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefixError {
    Empty,
    TooLong,
    /// Its base64 does not read, or is of text, which is written as text.
    NotBase64,
    /// More than [`MAX_PREFIXES`].
    TooMany,
    /// One is given twice, or is inside another.
    Nested,
}

impl fmt::Display for PrefixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a prefix is empty, which would be every key"),
            Self::TooLong => write!(f, "a prefix is longer than {MAX_PREFIX_BYTES} bytes"),
            Self::NotBase64 => f.write_str(
                "a prefix's base64 does not read, or is of text, which is written as text",
            ),
            Self::TooMany => write!(f, "there are more than {MAX_PREFIXES} prefixes"),
            Self::Nested => f.write_str("a prefix is there twice, or is inside another"),
        }
    }
}

impl std::error::Error for PrefixError {}

impl TryFrom<Written> for Prefix {
    type Error = PrefixError;

    fn try_from(written: Written) -> Result<Self, PrefixError> {
        match written {
            Written::Text(text) => Self::new(text.into_bytes()),
            Written::Bytes(Base64 { base64 }) => {
                let bytes = STANDARD
                    .decode(base64)
                    .map_err(|_| PrefixError::NotBase64)?;
                match std::str::from_utf8(&bytes) {
                    Ok(_) => Err(PrefixError::NotBase64),
                    Err(_) => Self::new(bytes),
                }
            }
        }
    }
}

impl From<Prefix> for Written {
    fn from(prefix: Prefix) -> Self {
        match String::from_utf8(prefix.0) {
            Ok(text) => Self::Text(text),
            Err(bytes) => Self::Bytes(Base64 {
                base64: STANDARD.encode(bytes.as_bytes()),
            }),
        }
    }
}

impl Prefix {
    pub fn new(bytes: Vec<u8>) -> Result<Self, PrefixError> {
        match bytes.len() {
            0 => Err(PrefixError::Empty),
            1..=MAX_PREFIX_BYTES => Ok(Self(bytes)),
            _ => Err(PrefixError::TooLong),
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Its text, or its base64 where it is not UTF-8.
    pub fn text(&self) -> Result<&str, String> {
        std::str::from_utf8(&self.0).map_err(|_| STANDARD.encode(&self.0))
    }
}

/// Without its bytes.
impl fmt::Debug for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Prefix({} bytes)", self.0.len())
    }
}

/// At most [`MAX_PREFIXES`] prefixes, in byte order, none inside another.
/// None at all authorizes no key.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(try_from = "Vec<Prefix>", into = "Vec<Prefix>")]
pub struct Prefixes(Vec<Prefix>);

impl TryFrom<Vec<Prefix>> for Prefixes {
    type Error = PrefixError;

    fn try_from(given: Vec<Prefix>) -> Result<Self, PrefixError> {
        Self::new(given)
    }
}

impl From<Prefixes> for Vec<Prefix> {
    fn from(prefixes: Prefixes) -> Self {
        prefixes.0
    }
}

impl Prefixes {
    /// The list as given, in byte order; refused where it is too long, or
    /// one of it is inside another.
    pub fn new(mut given: Vec<Prefix>) -> Result<Self, PrefixError> {
        if given.len() > MAX_PREFIXES {
            return Err(PrefixError::TooMany);
        }
        given.sort();
        // In byte order a prefix comes before everything it covers, and
        // nothing it does not cover comes between.
        let nested = given
            .windows(2)
            .any(|pair| pair[1].0.starts_with(&pair[0].0));
        match nested {
            true => Err(PrefixError::Nested),
            false => Ok(Self(given)),
        }
    }

    /// Whether a key of these bytes is under one of them.
    pub fn admits(&self, key: &[u8]) -> bool {
        self.0.iter().any(|prefix| key.starts_with(&prefix.0))
    }

    /// The prefixes that authorize exactly what both lists do: of two
    /// nested ones, the longer. `None` where that is more than
    /// [`MAX_PREFIXES`]: nothing is then authorized, rather than a part.
    pub fn meet(&self, other: &Self) -> Option<Self> {
        // Each of the result is one of the two lists' own, and no list
        // holds one twice, so there are never more than both hold.
        let mut both: Vec<Prefix> = self
            .0
            .iter()
            .filter(|prefix| other.admits(&prefix.0))
            .cloned()
            .collect();
        both.extend(
            other
                .0
                .iter()
                .filter(|prefix| self.admits(&prefix.0) && !self.0.contains(prefix))
                .cloned(),
        );
        Self::new(both).ok()
    }

    /// Whether `other` authorizes everything this does.
    pub fn within(&self, other: &Self) -> bool {
        self.0.iter().all(|prefix| other.admits(&prefix.0))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Prefix> {
        self.0.iter()
    }
}

/// The keys programs may reach, as in force for one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    prefixes: Prefixes,
}

/// A key a scope authorized. Only [`Scope::admit`] makes one.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ScopedKey(Vec<u8>);

impl Scope {
    pub fn new(prefixes: Prefixes) -> Self {
        Self { prefixes }
    }

    /// `key`, where it is authorized.
    pub fn admit(&self, key: Vec<u8>) -> Option<ScopedKey> {
        self.prefixes.admits(&key).then_some(ScopedKey(key))
    }

    pub fn prefixes(&self) -> &Prefixes {
        &self.prefixes
    }
}

impl ScopedKey {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Without its bytes.
impl fmt::Debug for ScopedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ScopedKey")
    }
}

/// `literal` as `MATCH` reads it as itself.
pub fn escape(literal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(literal.len() + 8);
    for byte in literal {
        if matches!(byte, b'*' | b'?' | b'[' | b']' | b'\\') {
            out.push(b'\\');
        }
        out.push(*byte);
    }
    out
}

/// One step of a pattern.
#[derive(Clone, PartialEq, Eq)]
enum Part {
    Byte(u8),
    Any,
    Run,
    Class { not: bool, ranges: Vec<(u8, u8)> },
}

/// A caller's glob, matched here and never sent.
#[derive(Clone, PartialEq, Eq)]
pub struct Pattern(Vec<Part>);

/// Without its text.
impl fmt::Debug for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pattern")
    }
}

impl Pattern {
    /// `None` where it is too long, or a class or an escape is not ended.
    pub fn parse(text: &[u8]) -> Option<Self> {
        if text.len() > MAX_PATTERN_BYTES {
            return None;
        }
        let mut parts = Vec::new();
        let mut rest = text.iter().copied();
        while let Some(byte) = rest.next() {
            parts.push(match byte {
                b'*' if parts.last() == Some(&Part::Run) => continue,
                b'*' => Part::Run,
                b'?' => Part::Any,
                b'\\' => Part::Byte(rest.next()?),
                b'[' => {
                    let mut next = rest.next()?;
                    let not = next == b'^';
                    if not {
                        next = rest.next()?;
                    }
                    let mut ranges = Vec::new();
                    while next != b']' {
                        let from = if next == b'\\' { rest.next()? } else { next };
                        next = rest.next()?;
                        if next == b'-' {
                            let to = match rest.next()? {
                                b'\\' => rest.next()?,
                                // `[a-]`: Redis would read on past the class.
                                b']' => return None,
                                to => to,
                            };
                            ranges.push((from.min(to), from.max(to)));
                            next = rest.next()?;
                        } else {
                            ranges.push((from, from));
                        }
                    }
                    Part::Class { not, ranges }
                }
                byte => Part::Byte(byte),
            });
        }
        Some(Self(parts))
    }

    /// The bytes every name it matches begins with.
    pub fn literal(&self) -> Vec<u8> {
        self.0
            .iter()
            .map_while(|part| match part {
                Part::Byte(byte) => Some(*byte),
                Part::Any | Part::Run | Part::Class { .. } => None,
            })
            .collect()
    }

    /// Goes back to the last `*` only, so the work is at most the
    /// pattern's length times the name's.
    pub fn matches(&self, name: &[u8]) -> bool {
        let (mut part, mut at) = (0, 0);
        let mut back: Option<(usize, usize)> = None;
        while at < name.len() {
            let one = match self.0.get(part) {
                Some(Part::Run) => {
                    back = Some((part + 1, at));
                    part += 1;
                    continue;
                }
                Some(Part::Any) => true,
                Some(Part::Byte(byte)) => *byte == name[at],
                Some(Part::Class { not, ranges }) => {
                    ranges
                        .iter()
                        .any(|(from, to)| (*from..=*to).contains(&name[at]))
                        != *not
                }
                None => false,
            };
            if one {
                part += 1;
                at += 1;
            } else if let Some((after, from)) = back {
                back = Some((after, from + 1));
                part = after;
                at = from + 1;
            } else {
                return false;
            }
        }
        self.0[part..].iter().all(|part| *part == Part::Run)
    }

    /// The same for a name that comes in parts, none of which is kept.
    pub(super) fn matcher(&self) -> Matcher {
        let mut runs = Places::default();
        let mut takes = vec![Places::default(); 256];
        for (at, part) in self.0.iter().enumerate() {
            match part {
                Part::Run => runs.add(at),
                Part::Byte(byte) => takes[usize::from(*byte)].add(at),
                Part::Any => takes.iter_mut().for_each(|places| places.add(at)),
                Part::Class { not, ranges } => {
                    for (byte, places) in (0..=u8::MAX).zip(&mut takes) {
                        let within = ranges
                            .iter()
                            .any(|(from, to)| (*from..=*to).contains(&byte));
                        if within != *not {
                            places.add(at);
                        }
                    }
                }
            }
        }
        let mut matcher = Matcher {
            takes,
            runs,
            end: self.0.len(),
            ends_in_run: self.0.last() == Some(&Part::Run),
            at: Places::default(),
        };
        matcher.restart();
        matcher
    }
}

/// Places in a pattern, its end among them: a bit for each.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Places([u64; MAX_PATTERN_BYTES / 64 + 1]);

impl Places {
    fn add(&mut self, at: usize) {
        self.0[at / 64] |= 1 << (at % 64);
    }

    fn has(&self, at: usize) -> bool {
        self.0[at / 64] & (1 << (at % 64)) != 0
    }

    fn and(mut self, other: &Self) -> Self {
        for (mine, theirs) in self.0.iter_mut().zip(other.0) {
            *mine &= theirs;
        }
        self
    }

    fn or(mut self, other: &Self) -> Self {
        for (mine, theirs) in self.0.iter_mut().zip(other.0) {
            *mine |= theirs;
        }
        self
    }

    /// Each one, a place further.
    fn next(mut self) -> Self {
        let mut carried = 0;
        for bits in &mut self.0 {
            (*bits, carried) = (*bits << 1 | carried, *bits >> 63);
        }
        self
    }
}

/// A [`Pattern`] on a name that comes in parts: every place of the pattern
/// the name so far may be at. Its work for a byte is the same whatever the
/// pattern and the name are.
pub(super) struct Matcher {
    /// By byte, the places that take it and go on.
    takes: Vec<Places>,
    /// The places of `*`, which take any byte and stay.
    runs: Places,
    end: usize,
    ends_in_run: bool,
    at: Places,
}

impl Matcher {
    /// For another name, from its first byte.
    pub fn restart(&mut self) {
        let mut first = Places::default();
        first.add(0);
        self.at = self.past_runs(first);
    }

    /// `*` may be of nothing. No two come together (`Pattern::parse`).
    fn past_runs(&self, at: Places) -> Places {
        at.or(&at.and(&self.runs).next())
    }

    pub fn feed(&mut self, part: &[u8]) {
        for byte in part {
            // Nothing more changes it: it is no match, or at a last `*`.
            if self.at == Places::default() || (self.ends_in_run && self.matches()) {
                return;
            }
            let went = self.at.and(&self.takes[usize::from(*byte)]).next();
            self.at = self.past_runs(went.or(&self.at.and(&self.runs)));
        }
    }

    /// Whether the name, if that is all of it, matches.
    pub fn matches(&self) -> bool {
        self.at.has(self.end)
    }
}

/// What `SCAN` is asked of `prefix` for `pattern`: the longer literal of
/// the two, or `None` where no name can be under both.
pub fn scan_literal(prefix: &Prefix, pattern: Option<&Pattern>) -> Option<Vec<u8>> {
    let begins = pattern.map(Pattern::literal).unwrap_or_default();
    if begins.starts_with(prefix.bytes()) {
        Some(begins)
    } else if prefix.bytes().starts_with(&begins) {
        Some(prefix.bytes().to_vec())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The list of `given`, for whatever nests in it.
    fn list(given: &[&str]) -> Prefixes {
        // The shortest of each nest, as `new` takes no other.
        let mut kept: Vec<Prefix> = Vec::new();
        let mut given: Vec<&str> = given.to_vec();
        given.sort_unstable();
        for each in given {
            if !kept
                .iter()
                .any(|prefix| each.as_bytes().starts_with(prefix.bytes()))
            {
                kept.push(Prefix::new(each.as_bytes().to_vec()).unwrap());
            }
        }
        Prefixes::new(kept).unwrap()
    }
    #[test]
    fn meet_is_exactly_both() {
        // Every list of up to two prefixes, and every key, over {a, b}.
        let mut words = vec![String::new()];
        for at in 0.. {
            if words[at].len() == 4 {
                break;
            }
            for c in ["a", "b"] {
                let w = format!("{}{c}", words[at]);
                words.push(w);
            }
        }
        let short: Vec<&str> = words
            .iter()
            .map(String::as_str)
            .filter(|w| (1..=3).contains(&w.len()))
            .collect();
        let mut lists = vec![list(&[])];
        for a in &short {
            for b in &short {
                lists.push(list(&[a, b]));
            }
        }
        for a in &lists {
            for b in &lists {
                let both = a.meet(b).unwrap();
                assert!(both == b.meet(a).unwrap() && both.within(a) && both.within(b));
                for key in &words {
                    assert_eq!(
                        both.admits(key.as_bytes()),
                        a.admits(key.as_bytes()) && b.admits(key.as_bytes())
                    );
                }
            }
        }
        assert!(!list(&[]).admits(b"a"));
    }
    #[test]
    fn a_pattern_reads_as_redis_reads_it() {
        let m = |p: &str, n: &str| Pattern::parse(p.as_bytes()).unwrap().matches(n.as_bytes());
        assert!(m("session:*", "session:1") && !m("session:*", "cart:1"));
        assert!(m("h?llo", "hello") && !m("h?llo", "hllo"));
        assert!(m("h[^e]llo", "hallo") && !m("h[^e]llo", "hello") && m("h[a-c]llo", "hbllo"));
        assert!(m("a\\*b", "a*b") && !m("a\\*b", "axb") && m("*", "") && !m("", "a"));
        assert!(m("a*b*c", "aXbYbZc") && !m("a*b*c", "aXbYbZ"));
        assert!(!m(&"a*".repeat(200), &format!("{}b", "a".repeat(100))));
        assert!(
            ["[a", "a\\", "[a-]"]
                .iter()
                .all(|p| Pattern::parse(p.as_bytes()).is_none())
        );
    }
    #[test]
    fn a_name_in_parts_matches_as_a_whole_one() {
        // Every pattern of up to four of these, on every name of up to four.
        let parts = ["a", "b", "?", "*", "[a]", "[^a]", "\\*"];
        let mut patterns = vec![String::new()];
        let mut names = vec![Vec::new()];
        for at in 0..1 + 7 + 49 + 343 {
            patterns.extend(
                parts
                    .iter()
                    .map(|part| format!("{}{part}", patterns[at]))
                    .collect::<Vec<_>>(),
            );
        }
        for at in 0..1 + 3 + 9 + 27 {
            for byte in *b"ab*" {
                names.push([names[at].as_slice(), &[byte]].concat());
            }
        }
        for text in &patterns {
            let pattern = Pattern::parse(text.as_bytes()).unwrap();
            let mut matcher = pattern.matcher();
            for name in &names {
                matcher.restart();
                let (one, two) = name.split_at(name.len() / 2);
                matcher.feed(one);
                matcher.feed(two);
                assert_eq!(matcher.matches(), pattern.matches(name), "{text} {name:?}");
            }
        }
        // As long as a pattern may be, over the edges of its bits.
        for (text, name) in [
            ("?".repeat(MAX_PATTERN_BYTES), "x".repeat(MAX_PATTERN_BYTES)),
            ("a*".repeat(256), "ab".repeat(300)),
            (
                format!("{}*z", "ab".repeat(255)),
                format!("{}cz", "ab".repeat(400)),
            ),
        ] {
            let pattern = Pattern::parse(text.as_bytes()).unwrap();
            for cut in 0..2 {
                let name = &name.as_bytes()[cut..];
                let mut matcher = pattern.matcher();
                name.chunks(7).for_each(|part| matcher.feed(part));
                assert_eq!(matcher.matches(), pattern.matches(name), "{cut}");
                assert_eq!(matcher.matches(), cut == 0);
            }
        }
    }

    #[test]
    fn a_pattern_never_widens_what_is_scanned() {
        let p = Prefix::new(b"session:".to_vec()).unwrap();
        let of = |t: &str| scan_literal(&p, Pattern::parse(t.as_bytes()).as_ref());
        assert_eq!(of("session:1*").unwrap(), b"session:1");
        assert_eq!(of("*").unwrap(), b"session:");
        assert_eq!(of("se*").unwrap(), b"session:");
        assert_eq!(of("cart:*"), None);
        assert_eq!(escape(b"a*[\\]?\xff"), b"a\\*\\[\\\\\\]\\?\xff");
    }

    #[test]
    fn a_list_is_never_longer_than_its_most() {
        let numbered = |from: usize, to: usize, start: &str| -> Vec<Prefix> {
            (from..to)
                .map(|at| Prefix::new(format!("{start}{at:03}:").into_bytes()).unwrap())
                .collect()
        };
        assert!(Prefixes::new(numbered(0, MAX_PREFIXES, "a")).is_ok());
        assert_eq!(
            Prefixes::new(numbered(0, MAX_PREFIXES + 1, "a")),
            Err(PrefixError::TooMany)
        );
        // Each covers the other's many: together 62, in neither order.
        let mut left = numbered(0, 31, "a");
        left.push(Prefix::new(b"b".to_vec()).unwrap());
        let mut right = numbered(0, 31, "b");
        right.push(Prefix::new(b"a".to_vec()).unwrap());
        let (left, right) = (Prefixes::new(left).unwrap(), Prefixes::new(right).unwrap());
        assert_eq!(left.meet(&right), None);
        assert_eq!(right.meet(&left), None);
        // The most a list holds meets itself.
        assert_eq!(left.meet(&left), Some(left.clone()));
    }

    #[test]
    fn a_prefix_has_one_spelling_and_a_list_no_nest() {
        for (written, bytes) in [
            (r#""session:""#, b"session:".as_slice()),
            (r#""a*[b]?\\:""#, br"a*[b]?\:".as_slice()),
            (r#""\u0000\n""#, b"\0\n".as_slice()),
            ("\"\u{43a}\"", "\u{43a}".as_bytes()),
            (r#"{"base64":"/wA="}"#, b"\xff\0".as_slice()),
        ] {
            let prefix: Prefix = serde_json::from_str(written).unwrap();
            assert_eq!(prefix.bytes(), bytes);
            let again = serde_json::to_string(&prefix).unwrap();
            assert_eq!(serde_json::from_str::<Prefix>(&again).unwrap(), prefix);
        }
        let long = format!("\"{}\"", "k".repeat(MAX_PREFIX_BYTES + 1));
        for refused in [
            r#""""#,
            r#"{"base64":""}"#,
            // `session:`, which is text.
            r#"{"base64":"c2Vzc2lvbjo="}"#,
            r#"{"base64":"*"}"#,
            r#"{"base64":"/wA=","text":"a"}"#,
            "7",
            &long,
        ] {
            assert!(
                serde_json::from_str::<Prefix>(refused).is_err(),
                "{refused}"
            );
        }
        for nested in [r#"["a","a"]"#, r#"["session:admin:","session:"]"#] {
            assert!(
                serde_json::from_str::<Prefixes>(nested).is_err(),
                "{nested}"
            );
        }
        let sorted: Prefixes = serde_json::from_str(r#"["b","a"]"#).unwrap();
        assert_eq!(serde_json::to_string(&sorted).unwrap(), r#"["a","b"]"#);
    }

    #[test]
    fn a_scope_admits_its_own_keys_and_says_none() {
        let scope = Scope::new(list(&["session:"]));
        assert_eq!(
            scope.admit(b"session:".to_vec()).unwrap().bytes(),
            b"session:"
        );
        assert!(scope.admit(b"cart:1".to_vec()).is_none());
        assert!(scope.admit(b"Session:1".to_vec()).is_none());
        assert!(scope.admit(b"session".to_vec()).is_none());
        assert!(
            Scope::new(Prefixes::default())
                .admit(b"a".to_vec())
                .is_none()
        );
        // One letter written two ways is two runs of bytes.
        let composed = Scope::new(list(&["\u{e9}"]));
        assert!(composed.admit("\u{e9}:1".into()).is_some());
        assert!(composed.admit("e\u{301}:1".into()).is_none());
        let marked = Scope::new(list(&["PRIVATE"]));
        let said = format!(
            "{marked:?} {:?} {:?}",
            marked.admit(b"PRIVATE-7f3a".to_vec()),
            Pattern::parse(b"PRIVATE*")
        );
        assert!(
            !said.contains("PRIVATE") && !said.contains("80, 82"),
            "{said}"
        );
    }
}
