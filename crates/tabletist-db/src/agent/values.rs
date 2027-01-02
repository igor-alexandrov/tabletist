//! Typed values as text, in one canonical form each: a decimal, a date
//! and a timestamp. The access crate reads a caller's values into these
//! forms; [`super::check_read`] checks them again, so that nothing reaches
//! a driver that a driver could read two ways.

/// The most significant digits of a decimal.
pub const MAX_DECIMAL_DIGITS: usize = 38;

/// `-?[0-9]+(\.[0-9]+)?` of at most [`MAX_DECIMAL_DIGITS`] significant
/// digits, as one canonical text: no leading zeros but the one before the
/// point, the fraction as written (its zeros say its scale), and no minus
/// on a zero.
pub fn decimal(text: &str) -> Option<String> {
    decimal_within(text, MAX_DECIMAL_DIGITS)
}

/// [`decimal`], of at most `most` significant digits.
pub(super) fn decimal_within(text: &str, most: usize) -> Option<String> {
    let (negative, unsigned) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = match unsigned.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (unsigned, None),
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(whole) || fraction.is_some_and(|fraction| !digits(fraction)) {
        return None;
    }
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let fraction = fraction.unwrap_or("");
    let significant = whole.trim_start_matches('0').len() + fraction.len();
    if significant > most || fraction.len() > most {
        return None;
    }
    let zero = whole == "0" && fraction.bytes().all(|byte| byte == b'0');
    let mut canonical = String::with_capacity(text.len());
    if negative && !zero {
        canonical.push('-');
    }
    canonical.push_str(whole);
    if !fraction.is_empty() {
        canonical.push('.');
        canonical.push_str(fraction);
    }
    Some(canonical)
}

/// A decimal in [`decimal`]'s form as SQLite is sent it, without losing a
/// significant digit: a 64-bit integer, exact, or else the binary double
/// whose shortest decimal writing is the decimal's own digits. A double is
/// a binary approximation: `176.25` and `1e20` are held exactly, but
/// `73.72` and `0.1` are the nearest binary fractions, which only read back
/// as those digits. SQLite compares and adds them as doubles, so a sum of
/// amounts may differ from its written total in its last bits. `None` for
/// one whose digits no double reads back as: SQLite has no decimal type,
/// and a NUMERIC column keeps a number as one of these two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SqliteNumber {
    Integer(i64),
    Real(f64),
}

/// The decimal `canonical` as SQLite is sent it, where no significant
/// digit is lost ([`SqliteNumber`]).
pub fn sqlite_number(canonical: &str) -> Option<SqliteNumber> {
    let (whole, fraction) = canonical.split_once('.').unwrap_or((canonical, ""));
    // A whole number, its fraction zeros or none: an integer, where it
    // fits one.
    if fraction.bytes().all(|byte| byte == b'0')
        && let Ok(integer) = whole.parse::<i64>()
    {
        return Some(SqliteNumber::Integer(integer));
    }
    let real = canonical
        .parse::<f64>()
        .ok()
        .filter(|real| real.is_finite())?;
    // Rust writes a double in its shortest form that reads back as it, with
    // no exponent: the same digits mean nothing was rounded.
    (trimmed(&real.to_string()) == trimmed(canonical)).then_some(SqliteNumber::Real(real))
}

/// A decimal's digits without the zeros that end its fraction, nor a point
/// left with nothing after it, nor the minus of a zero.
fn trimmed(text: &str) -> String {
    let (negative, unsigned) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let unsigned = match unsigned.split_once('.') {
        Some((whole, fraction)) => match fraction.trim_end_matches('0') {
            "" => whole.to_owned(),
            fraction => format!("{whole}.{fraction}"),
        },
        None => unsigned.to_owned(),
    };
    let unsigned = match unsigned.trim_start_matches('0') {
        "" => "0".to_owned(),
        rest if rest.starts_with('.') => format!("0{rest}"),
        rest => rest.to_owned(),
    };
    match negative && unsigned != "0" {
        true => format!("-{unsigned}"),
        false => unsigned,
    }
}

/// Whether a decimal in [`decimal`]'s form is held by `DECIMAL(precision,
/// scale)` as it is: at most `precision - scale` digits before the point,
/// and at most `scale` after it but for zeros that end it. A cast to one
/// that does not hold it would round it, or clip it to its largest value.
pub fn fits(canonical: &str, precision: u32, scale: u32) -> bool {
    let unsigned = canonical.strip_prefix('-').unwrap_or(canonical);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let whole = whole.trim_start_matches('0').len();
    let fraction = fraction.trim_end_matches('0').len();
    let (precision, scale) = (precision as usize, scale as usize);
    scale <= precision && whole <= precision - scale && fraction <= scale
}

/// `YYYY-MM-DD`, a day the calendar has, from year 1 to 9999.
pub fn date(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = &text[range];
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (year >= 1 && (1..=days).contains(&day)).then(|| text.to_owned())
}

/// `YYYY-MM-DD HH:MM[:SS[.f]]`, a `T` or a space between, at most six
/// digits of a second's fraction, and no zone, as `YYYY-MM-DD HH:MM:SS`
/// with the fraction as written.
pub fn timestamp(text: &str) -> Option<String> {
    timestamp_within(text, 6)
}

/// [`timestamp`], with at most `most` digits of a second's fraction.
pub(super) fn timestamp_within(text: &str, most: usize) -> Option<String> {
    if text.len() < 16 || !text.is_char_boundary(10) {
        return None;
    }
    let day = date(&text[..10])?;
    let rest = match &text[10..] {
        rest if rest.starts_with(['T', ' ']) => &rest[1..],
        _ => return None,
    };
    let two = |part: &str, most: u32| -> Option<u32> {
        (part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
            .filter(|value| *value <= most)
    };
    let mut parts = rest.splitn(3, ':');
    let hour = two(parts.next()?, 23)?;
    let minute = two(parts.next()?, 59)?;
    let (second, fraction) = match parts.next() {
        None => (0, None),
        Some(seconds) => match seconds.split_once('.') {
            None => (two(seconds, 59)?, None),
            Some((whole, fraction)) => {
                let fits = !fraction.is_empty()
                    && fraction.len() <= most
                    && fraction.bytes().all(|byte| byte.is_ascii_digit());
                if !fits {
                    return None;
                }
                (two(whole, 59)?, Some(fraction))
            }
        },
    };
    let mut canonical = format!("{day} {hour:02}:{minute:02}:{second:02}");
    if let Some(fraction) = fraction {
        canonical.push('.');
        canonical.push_str(fraction);
    }
    Some(canonical)
}

/// Days from 1970-01-01 to the date `canonical` ([`date`]'s form), for a
/// driver that binds a date as a number of days.
pub fn days_since_epoch(canonical: &str) -> Option<i64> {
    let part = |range: std::ops::Range<usize>| canonical.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (part(0..4)?, part(5..7)?, part(8..10)?);
    // Howard Hinnant's days_from_civil.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    Some(era * 146_097 + of_era_days - 719_468)
}

/// Microseconds from 1970-01-01 00:00 to the timestamp `canonical`
/// ([`timestamp`]'s form), for a driver that binds one as a number.
pub fn micros_since_epoch(canonical: &str) -> Option<i64> {
    let days = days_since_epoch(canonical.get(..10)?)?;
    let part = |range: std::ops::Range<usize>| canonical.get(range)?.parse::<i64>().ok();
    let (hour, minute, second) = (part(11..13)?, part(14..16)?, part(17..19)?);
    let micros = match canonical.get(19..) {
        Some(fraction) if !fraction.is_empty() => {
            let digits = fraction.strip_prefix('.')?;
            format!("{digits:0<6}").parse::<i64>().ok()?
        }
        _ => 0,
    };
    Some(((days * 24 + hour) * 60 + minute) * 60_000_000 + second * 1_000_000 + micros)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decimal_is_an_sqlite_number_only_where_it_keeps_every_digit() {
        use SqliteNumber::{Integer, Real};
        for (text, held) in [
            ("0", Some(Integer(0))),
            ("100", Some(Integer(100))),
            ("100.000", Some(Integer(100))),
            ("-42", Some(Integer(-42))),
            ("9223372036854775807", Some(Integer(i64::MAX))),
            ("-9223372036854775808", Some(Integer(i64::MIN))),
            // Two neighbours past what a double tells apart: each itself.
            ("9007199254740992", Some(Integer(9_007_199_254_740_992))),
            ("9007199254740993", Some(Integer(9_007_199_254_740_993))),
            // Common amounts: the double whose shortest writing they are.
            ("73.72", Some(Real(73.72))),
            ("19.99", Some(Real(19.99))),
            ("0.1", Some(Real(0.1))),
            ("-0.05", Some(Real(-0.05))),
            ("176.250", Some(Real(176.25))),
            ("123456789012.345", Some(Real(123_456_789_012.345))),
            // A whole number past an integer that a double writes as it is.
            ("100000000000000000000", Some(Real(1e20))),
            // Rounded either way: refused.
            ("9223372036854775808", None),
            ("12345678901234567890.0123456789", None),
            ("0.12345678901234567890", None),
            ("9007199254740993.5", None),
        ] {
            assert_eq!(sqlite_number(text), held, "{text}");
        }
    }

    #[test]
    fn a_decimal_fits_a_decimal_type_only_without_rounding() {
        for (text, precision, scale, fits_it) in [
            ("12345678901234567890.0123456789", 30, 10, true),
            ("12345678901234567890.01234567891", 30, 10, false),
            ("123456789012345678901.0123456789", 30, 10, false),
            ("176.25", 10, 2, true),
            ("176.250", 10, 2, true),
            ("176.255", 10, 2, false),
            ("-99999999.99", 10, 2, true),
            ("100000000", 10, 2, false),
            ("0.5", 1, 0, false),
            ("7", 1, 0, true),
            ("0", 5, 5, true),
        ] {
            assert_eq!(
                fits(text, precision, scale),
                fits_it,
                "{text} {precision},{scale}"
            );
        }
    }

    #[test]
    fn days_and_micros_count_from_the_epoch() {
        assert_eq!(days_since_epoch("1970-01-01"), Some(0));
        assert_eq!(days_since_epoch("2026-12-01"), Some(20_788));
        assert_eq!(days_since_epoch("1969-12-31"), Some(-1));
        assert_eq!(days_since_epoch("2000-03-01"), Some(11_017));
        assert_eq!(micros_since_epoch("1970-01-01 00:00:01"), Some(1_000_000));
        assert_eq!(
            micros_since_epoch("1970-01-02 01:02:03.5"),
            Some(((24 + 1) * 3600 + 2 * 60 + 3) * 1_000_000 + 500_000)
        );
    }
}
