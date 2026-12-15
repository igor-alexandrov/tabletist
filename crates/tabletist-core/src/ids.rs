//! The moment an identifier was made at, where it holds one: a UUIDv7 and
//! a ULID begin with 48 bits of milliseconds since 1970
//! (`docs/superpowers/specs/2026-12-14-time-in-ids-design.md`).
//!
//! A value is judged by itself, so what only looks like one has to be
//! turned away: by its form, and by a time nothing was made at.

use jiff::{SignedDuration, Timestamp};
use tabletist_db::Value;

/// 1990-01-01, in milliseconds since 1970: the first a UUIDv7 is taken to
/// be of. Rows older than UUIDv7 are given ids of their own dates. Sixteen
/// bytes of a hash have its version and variant once in 64, and then a time
/// up to the year 10889: this leaves few of them.
const UUID_FROM: i64 = 631_152_000_000;

/// 2016-01-01, the year ULIDs were published. Text of 26 digits, which has
/// a ULID's form, is never of a time between this and 2039.
const ULID_FROM: i64 = 1_451_606_400_000;

/// How far ahead of `now` an id can be: a server's clock can run fast.
const AHEAD: SignedDuration = SignedDuration::from_hours(24);

/// When the UUIDv7 or the ULID that is the whole of `value` was made.
/// `None` for any other value. Nothing of a value of another length is
/// read, however big it is.
pub fn created(value: &Value, now: Timestamp) -> Option<Timestamp> {
    match value {
        Value::Text(text) => created_in(text, now),
        Value::Bytes(bytes) => uuid_made(bytes.as_ref().try_into().ok()?, now),
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => None,
    }
}

/// [`created`], of a value that is the text `text`.
pub fn created_in(text: &str, now: Timestamp) -> Option<Timestamp> {
    match text.len() {
        36 => uuid_made(&uuid_bytes(text)?, now),
        26 => plausible(ulid_millis(text)?, ULID_FROM, now),
        _ => None,
    }
}

/// When the UUIDv7 `bytes` was made.
fn uuid_made(bytes: &[u8; 16], now: Timestamp) -> Option<Timestamp> {
    let version = bytes[6] >> 4;
    let variant = bytes[8] >> 6;
    if version != 7 || variant != 0b10 {
        return None;
    }
    let millis = bytes[..6]
        .iter()
        .fold(0, |millis, byte| millis << 8 | i64::from(*byte));
    plausible(millis, UUID_FROM, now)
}

/// The bytes of a UUID written with its hyphens, in either case.
fn uuid_bytes(text: &str) -> Option<[u8; 16]> {
    let mut bytes = [0; 16];
    let mut digits = 0;
    for (at, character) in text.chars().enumerate() {
        if matches!(at, 8 | 13 | 18 | 23) {
            if character != '-' {
                return None;
            }
            continue;
        }
        let digit = u8::try_from(character.to_digit(16)?).ok()?;
        let byte: &mut u8 = bytes.get_mut(digits / 2)?;
        *byte = *byte << 4 | digit;
        digits += 1;
    }
    (digits == 32).then_some(bytes)
}

/// The milliseconds a text of a ULID's form begins with: Crockford's
/// base32, which has no I, L, O and U, all in one case. Ten characters
/// hold 50 bits, so a first one past 7 is more than the 48 there are.
fn ulid_millis(text: &str) -> Option<i64> {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let upper = text.bytes().any(|byte| byte.is_ascii_uppercase());
    let lower = text.bytes().any(|byte| byte.is_ascii_lowercase());
    if upper && lower || !matches!(text.as_bytes().first(), Some(b'0'..=b'7')) {
        return None;
    }
    let mut millis = 0;
    for (at, byte) in text.bytes().enumerate() {
        let byte = byte.to_ascii_uppercase();
        let digit = ALPHABET.iter().position(|letter| *letter == byte)?;
        if at < 10 {
            millis = millis << 5 | i64::try_from(digit).ok()?;
        }
    }
    Some(millis)
}

/// `millis` as a time, where an id could have been made at it.
fn plausible(millis: i64, from: i64, now: Timestamp) -> Option<Timestamp> {
    let at = Timestamp::from_millisecond(millis).ok()?;
    (millis >= from && at.duration_since(now) <= AHEAD).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 9562, appendix A.6: 22 February 2022, 14:22:22 at GMT-05:00.
    const RFC: &str = "017F22E2-79B0-7CC3-98C4-DC0C0C07398F";
    /// The ULID specification's own example.
    const ULID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

    fn now() -> Timestamp {
        "2026-12-14T12:00:00Z".parse().unwrap()
    }

    fn made(text: &str) -> Option<String> {
        created_in(text, now()).map(|at| at.to_string())
    }

    fn bytes(text: &str) -> Value {
        Value::Bytes(uuid_bytes(text).unwrap().to_vec().into())
    }

    /// The UUIDv7 made at `at`.
    fn uuid_at(at: &str) -> String {
        let millis = at.parse::<Timestamp>().unwrap().as_millisecond();
        let hex = format!("{millis:012x}");
        format!("{}-{}-7cc3-98c4-dc0c0c07398f", &hex[..8], &hex[8..])
    }

    /// The ULID made at `at`.
    fn ulid_at(at: &str) -> String {
        let millis = at.parse::<Timestamp>().unwrap().as_millisecond();
        let digits = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
        let time = (0..10).rev().map(|place| {
            let digit = millis >> (5 * place) & 31;
            char::from(digits[usize::try_from(digit).unwrap()])
        });
        time.chain("TSV4RRFFQ69G5FAV".chars()).collect()
    }

    #[test]
    fn a_uuidv7_says_when_it_was_made_in_every_form_it_is_kept_in() {
        let at = "2022-02-22T19:22:22Z";
        assert_eq!(made(RFC).as_deref(), Some(at));
        assert_eq!(made(&RFC.to_lowercase()).as_deref(), Some(at));
        for value in [Value::Text(RFC.into()), bytes(RFC)] {
            let made = created(&value, now()).map(|at| at.to_string());
            assert_eq!(made.as_deref(), Some(at), "{value:?}");
        }
    }

    #[test]
    fn a_ulid_says_when_it_was_made_in_either_case() {
        let at = "2016-07-30T23:54:10.259Z";
        assert_eq!(made(ULID).as_deref(), Some(at));
        assert_eq!(made(&ULID.to_lowercase()).as_deref(), Some(at));
    }

    #[test]
    fn what_is_nearly_a_uuidv7_says_nothing() {
        for (text, why) in [
            ("C232AB00-9414-11EC-B3C8-9F6BDECED846", "version 1"),
            ("919108f7-52d1-4320-9bac-f847db4148a8", "version 4"),
            ("1EC9414C-232A-6B00-B3C8-9F6BDECED846", "version 6"),
            ("017F22E2-79B0-7CC3-18C4-DC0C0C07398F", "another variant"),
            ("017F22E2-79B0-7CC3-D8C4-DC0C0C07398F", "another variant"),
            ("017F22E279B07CC398C4DC0C0C07398F", "no hyphens"),
            ("{017F22E2-79B0-7CC3-98C4-DC0C0C0739}", "not its digits"),
            ("017F22E27-9B0-7CC3-98C4-DC0C0C07398F", "a hyphen moved"),
            ("017F22E2-79B0-7CC3-98C4-DC0C0C07398G", "no hex digit"),
            (" 017F22E2-79B0-7CC3-98C4-DC0C0C07398", "a space"),
            ("017F22E2-79B0-7CC3-98C4-DC0C0C0739é", "no ASCII"),
            ("00000000-0000-7000-8000-000000000000", "made in 1970"),
            ("d41d8cd9-8f00-7204-a980-0998ecf8427e", "a hash"),
        ] {
            assert_eq!(made(text), None, "{why}: {text}");
        }
        // Fifteen bytes and seventeen are no UUID.
        for length in [0, 15, 17] {
            let value = Value::Bytes(vec![0x77; length].into());
            assert_eq!(created(&value, now()), None);
        }
        for value in [Value::Null, Value::Bool(true), Value::Int(7)] {
            assert_eq!(created(&value, now()), None);
        }
    }

    #[test]
    fn what_is_nearly_a_ulid_says_nothing() {
        for (text, why) in [
            ("01ARZ3NDEKTSV4RRFFQ69G5FA", "25 characters"),
            ("01ARZ3NDEKTSV4RRFFQ69G5FAVV", "27 characters"),
            ("01ARZ3NDEKTSV4RRFFQ69G5FAU", "a letter it has not"),
            ("01ARZ3NDEKTSV4RRFFQ69G5FAI", "a letter it has not"),
            ("01ARZ3NDEKTSV4RRFFQ69G5fav", "both cases"),
            ("01ARZ3NDEKTSV4RRFFQ69G5FA ", "a space"),
            ("81ARZ3NDEKTSV4RRFFQ69G5FAV", "past 48 bits"),
            ("7ZZZZZZZZZZZZZZZZZZZZZZZZZ", "made in 10889"),
            ("1234ABCDEFGHJKMNPQRSTVWXYZ", "made in 3111"),
            ("abcdefghjkmnpqrstvwxyzabcd", "a word"),
        ] {
            assert_eq!(made(text), None, "{why}: {text}");
        }
    }

    #[test]
    fn a_number_of_26_digits_is_no_ulid() {
        for start in 0..100 {
            for rest in ["0", "9"] {
                let number = format!("{start:02}{}", rest.repeat(24));
                assert_eq!(made(&number), None, "{number}");
            }
        }
    }

    #[test]
    fn a_time_nothing_was_made_at_is_no_ids() {
        for (at, uuid, ulid) in [
            ("1989-12-31T23:59:59.999Z", false, false),
            ("1990-01-01T00:00:00Z", true, false),
            ("2015-12-31T23:59:59.999Z", true, false),
            ("2016-01-01T00:00:00Z", true, true),
            ("2026-12-14T12:00:00Z", true, true),
            // A clock that runs fast, and one that is not believed.
            ("2026-12-15T12:00:00Z", true, true),
            ("2026-12-15T12:00:00.001Z", false, false),
        ] {
            assert_eq!(made(&uuid_at(at)).is_some(), uuid, "UUID of {at}");
            assert_eq!(made(&ulid_at(at)).is_some(), ulid, "ULID of {at}");
        }
    }
}
