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
    if significant > MAX_DECIMAL_DIGITS || fraction.len() > MAX_DECIMAL_DIGITS {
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
                    && fraction.len() <= 6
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
