//! A `SCAN`'s reply on its way to the decoder, without the names that are
//! too long: each is read past as it comes, none of it kept, and a null
//! takes its place. One such name is then no reason to give none of those
//! around it, and the decoder's limit (`capped.rs`) stays what it is.
//!
//! What was read past is counted, and of it the names that were asked for:
//! a name that is not authorized is in no number that is told.
//!
//! Only the shape of a `SCAN`'s reply is followed. Anything else goes to
//! the decoder as it came, under its limit; a null of the server's own is
//! told from one made here by their number.

use std::sync::{Arc, Mutex, PoisonError};

use super::scope::{Matcher, Pattern};

/// The longest name that is given: a longer key cannot be asked for.
pub(super) const NAME_LIMIT: usize = 16 * 1024;

/// The most bytes of one reply that are taken from the socket, read past
/// or not, its headers among them.
pub(super) const WIRE_LIMIT: usize = 32 * 1024 * 1024;

/// The longest header that is followed: a letter, 20 digits and the end of
/// the line, with some to spare.
const HEADER: usize = 32;

/// What was read past, of one reply.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Passed {
    /// Every name, authorized or not: never told.
    pub names: u64,
    /// Those under the literal and of the pattern.
    pub asked: u64,
    pub bytes: usize,
}

/// Told of while the reply comes, and after its connection is gone.
#[derive(Clone, Default)]
pub(super) struct Tally(Arc<Mutex<Passed>>);

impl Tally {
    pub fn get(&self) -> Passed {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, more: Passed) {
        let mut passed = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        passed.names += more.names;
        passed.asked += more.asked;
        passed.bytes += more.bytes;
    }
}

/// Why no more of a reply is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    /// It is, or says it will be, longer than [`WIRE_LIMIT`].
    TooLarge,
    /// A name did not end where its length said.
    Broken,
}

/// What comes next. A header is gathered in `Sieve::line`.
enum State {
    /// The reply's own header: a list of two.
    Reply,
    CursorHeader,
    NamesHeader,
    NameHeader,
    /// The rest of a string that is given, its line's end with it.
    Given(usize),
    /// The rest of a name that is read past.
    Past(usize),
    /// Its line's end, of which so many bytes came.
    PastEnd(usize),
    /// Nothing that is followed: after the last name, or no such reply.
    Through,
}

pub(super) struct Sieve {
    literal: Vec<u8>,
    pattern: Option<Pattern>,
    /// Made for the first name that is read past.
    matcher: Option<Matcher>,
    /// How much of the name at hand came, and whether it is under the
    /// literal so far.
    at: usize,
    under: bool,
    state: State,
    line: Vec<u8>,
    /// Names that are still to come, the one at hand among them. `None`
    /// before their header.
    names: Option<u64>,
    /// What may still be taken from the socket.
    wire: usize,
    /// For the decoder, and how much of it was given.
    out: Vec<u8>,
    given: usize,
    tally: Tally,
}

impl Sieve {
    /// For the names under `literal` that `pattern` matches.
    pub fn new(literal: &[u8], pattern: Option<&Pattern>, tally: Tally) -> Self {
        Self {
            literal: literal.to_vec(),
            pattern: pattern.cloned(),
            matcher: None,
            at: 0,
            under: true,
            state: State::Reply,
            line: Vec::new(),
            names: None,
            wire: WIRE_LIMIT,
            out: Vec::new(),
            given: 0,
            tally,
        }
    }

    /// How much to read of the socket at most: one byte past the limit,
    /// which tells a reply of just the limit from a longer one.
    pub fn room(&self) -> usize {
        self.wire + 1
    }

    /// What the decoder has not been given.
    pub fn ready(&self) -> &[u8] {
        &self.out[self.given..]
    }

    /// The decoder took so much of it.
    pub fn took(&mut self, bytes: usize) {
        self.given += bytes;
        if self.given >= self.out.len() {
            self.out.clear();
            self.given = 0;
        }
    }

    /// The next bytes of the reply. What of them is for the decoder is
    /// [`Self::ready`] then: never more than came, and a header.
    pub fn feed(&mut self, mut bytes: &[u8]) -> Result<(), Fault> {
        self.wire = self.wire.checked_sub(bytes.len()).ok_or(Fault::TooLarge)?;
        while !bytes.is_empty() {
            bytes = match self.state {
                State::Through => {
                    self.out.extend_from_slice(bytes);
                    &[]
                }
                State::Given(left) => {
                    let (part, rest) = bytes.split_at(left.min(bytes.len()));
                    self.out.extend_from_slice(part);
                    self.state = match left - part.len() {
                        0 => self.after(),
                        left => State::Given(left),
                    };
                    rest
                }
                State::Past(left) => {
                    let (part, rest) = bytes.split_at(left.min(bytes.len()));
                    self.pass(part);
                    self.state = match left - part.len() {
                        0 => State::PastEnd(0),
                        left => State::Past(left),
                    };
                    rest
                }
                State::PastEnd(at) => {
                    if bytes[0] != b"\r\n"[at] {
                        return Err(Fault::Broken);
                    }
                    self.state = match at {
                        0 => State::PastEnd(1),
                        _ => {
                            self.passed();
                            self.after()
                        }
                    };
                    &bytes[1..]
                }
                State::Reply | State::CursorHeader | State::NamesHeader | State::NameHeader => {
                    self.line.push(bytes[0]);
                    if self.line.ends_with(b"\r\n") {
                        self.header()?;
                    } else if self.line.len() >= HEADER {
                        self.through();
                    }
                    &bytes[1..]
                }
            };
        }
        Ok(())
    }

    /// A whole header is in.
    fn header(&mut self) -> Result<(), Fault> {
        let (kind, number) = match self.line.as_slice() {
            [kind, digits @ .., b'\r', b'\n'] => (*kind, number(digits)),
            // An empty line.
            _ => (0, None),
        };
        let next = match (&self.state, kind, number) {
            (State::Reply, b'*', Some(2)) => State::CursorHeader,
            (State::CursorHeader, b'$', Some(length)) if length <= NAME_LIMIT as u64 => {
                State::Given(length as usize + 2)
            }
            (State::NamesHeader, b'*', Some(names)) => {
                self.names = Some(names);
                match names {
                    0 => State::Through,
                    _ => State::NameHeader,
                }
            }
            (State::NameHeader, b'$', Some(length)) if length <= NAME_LIMIT as u64 => {
                State::Given(length as usize + 2)
            }
            (State::NameHeader, b'$', Some(length)) => {
                // Not begun, where it cannot be ended.
                let length = usize::try_from(length)
                    .ok()
                    .filter(|length| *length <= self.wire)
                    .ok_or(Fault::TooLarge)?;
                self.line.clear();
                self.at = 0;
                self.under = true;
                match (&mut self.matcher, &self.pattern) {
                    (Some(matcher), _) => matcher.restart(),
                    (none, Some(pattern)) => *none = Some(pattern.matcher()),
                    (None, None) => {}
                }
                State::Past(length)
            }
            _ => State::Through,
        };
        self.out.append(&mut self.line);
        self.state = next;
        Ok(())
    }

    /// The rest goes to the decoder as it comes.
    fn through(&mut self) {
        self.out.append(&mut self.line);
        self.state = State::Through;
    }

    /// What comes after a string.
    fn after(&mut self) -> State {
        match &mut self.names {
            None => State::NamesHeader,
            Some(names) => {
                *names -= 1;
                match names {
                    0 => State::Through,
                    _ => State::NameHeader,
                }
            }
        }
    }

    /// More of a name that is read past.
    fn pass(&mut self, part: &[u8]) {
        self.tally.add(Passed {
            bytes: part.len(),
            ..Passed::default()
        });
        if self.under && self.at < self.literal.len() {
            let literal = &self.literal[self.at..];
            let both = literal.len().min(part.len());
            self.under = literal[..both] == part[..both];
        }
        self.at += part.len();
        if self.under
            && let Some(matcher) = &mut self.matcher
        {
            matcher.feed(part);
        }
    }

    /// All of one was.
    fn passed(&mut self) {
        let asked = self.under
            && self.at >= self.literal.len()
            && self.matcher.as_ref().is_none_or(Matcher::matches);
        self.tally.add(Passed {
            names: 1,
            asked: u64::from(asked),
            bytes: 0,
        });
        self.out.extend_from_slice(b"_\r\n");
    }
}

/// A header's number, in digits alone.
fn number(digits: &[u8]) -> Option<u64> {
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(bytes: &[u8]) -> Vec<u8> {
        [format!("${}\r\n", bytes.len()).as_bytes(), bytes, b"\r\n"].concat()
    }

    /// A step's reply of these names.
    fn reply(names: &[&[u8]]) -> Vec<u8> {
        let mut reply = b"*2\r\n$2\r\n17\r\n".to_vec();
        reply.extend(format!("*{}\r\n", names.len()).into_bytes());
        for name in names {
            reply.extend(string(name));
        }
        reply
    }

    /// What the decoder is given of `reply`, that comes `step` bytes at a
    /// time, and what was read past.
    fn sieved(
        reply: &[u8],
        pattern: Option<&str>,
        step: usize,
    ) -> (Result<Vec<u8>, Fault>, Passed) {
        let tally = Tally::default();
        let pattern = pattern.map(|text| Pattern::parse(text.as_bytes()).unwrap());
        let mut sieve = Sieve::new(b"app:", pattern.as_ref(), tally.clone());
        let mut given = Vec::new();
        for part in reply.chunks(step) {
            if let Err(fault) = sieve.feed(part) {
                return (Err(fault), tally.get());
            }
            // No more is held than came, and what is short of a header.
            assert!(sieve.ready().len() <= part.len() + HEADER);
            given.extend_from_slice(sieve.ready());
            sieve.took(sieve.ready().len());
        }
        (Ok(given), tally.get())
    }

    fn long(start: &str, end: &str) -> Vec<u8> {
        [start.as_bytes(), &[b'k'; NAME_LIMIT], end.as_bytes()].concat()
    }

    #[test]
    fn a_name_too_long_becomes_a_null_however_the_reply_is_cut() {
        let most = [b"app:".as_slice(), &[b'k'; NAME_LIMIT - 4]].concat();
        let names = [
            b"app:1".to_vec(),
            long("app:", ""),
            most.clone(),
            b"".to_vec(),
            long("secret:", ""),
            b"app:\r\n$9\r\n".to_vec(),
            long("app:", ":end"),
        ];
        let names: Vec<&[u8]> = names.iter().map(Vec::as_slice).collect();
        let mut expected = b"*2\r\n$2\r\n17\r\n*7\r\n".to_vec();
        for name in &names {
            match name.len() > NAME_LIMIT {
                true => expected.extend(b"_\r\n"),
                false => expected.extend(string(name)),
            }
        }
        let bytes = long("app:", "").len() + long("secret:", "").len() + long("app:", ":end").len();
        for step in [1, 2, 3, 7, 1000, 1 << 20] {
            // The pattern, and how many of the three it asks for.
            for (pattern, asked) in [
                (None, 2),
                (Some("app:*"), 2),
                (Some("app:*:end"), 1),
                (Some("app:k*[^x]nd"), 1),
                (Some("app:?"), 0),
                (Some("secret:*"), 0),
            ] {
                let (given, passed) = sieved(&reply(&names), pattern, step);
                assert!(given.unwrap() == expected, "{pattern:?} {step}");
                assert_eq!(
                    passed,
                    Passed {
                        names: 3,
                        asked,
                        bytes
                    },
                    "{pattern:?} {step}"
                );
            }
        }
    }

    #[test]
    fn what_is_no_scans_reply_goes_on_as_it_came() {
        for other in [
            "-NOPERM this user has no permissions to run the 'scan' command\r\n",
            "*3\r\n$1\r\n0\r\n*0\r\n*0\r\n",
            "*2\r\n:7\r\n*0\r\n",
            "*2\r\n$1\r\n0\r\n%1\r\n+a\r\n+b\r\n",
            "*2\r\n$1\r\n0\r\n*1\r\n_\r\n",
            "*2\r\n$1\r\n0\r\n*1\r\n$-1\r\n",
            "*2\r\n$1\r\n0\r\n*1\r\n$+99999\r\n",
            "*2\r\n$1\r\n0\r\n*99999999999999999999999999999999999999\r\n",
            "*2\r\n$1\r\n0\r\n*0\r\n+more\r\n",
            "$5\r\nhello\r\n",
            "\r\n\r\n",
        ] {
            for step in [1, 5, 100] {
                let (given, passed) = sieved(other.as_bytes(), None, step);
                assert_eq!(given.unwrap(), other.as_bytes(), "{other:?} {step}");
                assert_eq!(passed, Passed::default());
            }
        }
    }

    #[test]
    fn a_name_that_does_not_end_as_it_said_ends_the_reply() {
        for end in ["\n\r", "\rx", "kk"] {
            let mut broken = reply(&[&long("app:", "")]);
            broken.truncate(broken.len() - 2);
            broken.extend(end.as_bytes());
            let (given, passed) = sieved(&broken, None, 100);
            assert_eq!(given, Err(Fault::Broken));
            assert_eq!((passed.names, passed.asked), (0, 0));
        }
    }

    #[test]
    fn no_more_than_the_limit_is_taken_and_a_name_past_it_is_not_begun() {
        // Said to be longer than may come.
        for length in ["33554432", "536870912", "18446744073709551615"] {
            let begun = format!("*2\r\n$1\r\n0\r\n*1\r\n${length}\r\n");
            let (given, passed) = sieved(begun.as_bytes(), None, 7);
            assert_eq!((given, passed.bytes), (Err(Fault::TooLarge), 0), "{length}");
        }
        // And many that are longer together.
        let mut sieve = Sieve::new(b"app:", None, Tally::default());
        sieve.feed(b"*2\r\n$1\r\n0\r\n*1000000\r\n").unwrap();
        let name = string(&long("app:", ""));
        let mut taken = 0;
        while sieve.feed(&name).is_ok() {
            taken += name.len();
        }
        assert!(taken <= WIRE_LIMIT && taken > WIRE_LIMIT - 2 * name.len());
    }
}
