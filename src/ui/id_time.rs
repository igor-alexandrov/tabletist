//! When an identifier was made, in words: what the grid says of a UUIDv7
//! or a ULID under the pointer, and the row panel under its value
//! (`docs/superpowers/specs/2026-12-14-time-in-ids-design.md`). Which
//! values are one is [`crate::ids`]'s to say.

use jiff::tz::TimeZone;
use jiff::{Timestamp, Unit};
use tabletist_db::{NewValue, Value};

use crate::i18n::{Locale, fill, gettext, ngettext, number, pgettext};
use crate::ids;
use crate::model::Workspace;
use crate::theme::Look;
use crate::ui::date_line;

/// What the words need besides the value.
#[derive(Clone)]
pub struct Skin<'a> {
    /// The zone the time is said in: the settings' one on every engine, as
    /// an id holds a moment, and the system's until a named one is read.
    zone: TimeZone,
    look: &'a Look,
    locale: Locale,
}

impl<'a> Skin<'a> {
    pub fn of(workspace: &Workspace, look: &'a Look, locale: Locale) -> Self {
        Self {
            zone: workspace.zone.clone().unwrap_or_else(TimeZone::system),
            look,
            locale,
        }
    }

    /// "Created 13 Dec 2026, 09:30 · 3 days ago", where `value` is an
    /// identifier that holds its time.
    pub fn created(&self, value: &Value) -> Option<String> {
        let now = now()?;
        Some(self.words(ids::created(value, now)?, now))
    }

    /// [`Skin::created`], of a pending value.
    pub fn created_new(&self, value: &NewValue) -> Option<String> {
        let NewValue::Text(text) = value else {
            return None;
        };
        let now = now()?;
        Some(self.words(ids::created_in(text, now)?, now))
    }

    fn words(&self, at: Timestamp, now: Timestamp) -> String {
        let locale = self.locale;
        let local = at.to_zoned(self.zone.clone());
        let time = format!("{:02}:{:02}", local.hour(), local.minute());
        self.look.label(&fill(
            // Translators: when the row's identifier (a UUIDv7, a ULID) was
            // made: "Created 13 Dec 2026, 09:30 · 3 days ago".
            &gettext(locale, "Created {day}, {time} · {ago}"),
            &[
                ("{day}", &date_line::dated_day(local.date(), locale)),
                ("{time}", &time),
                ("{ago}", &ago(at, now, &self.zone, locale)),
            ],
        ))
    }
}

/// The time it is, which a test can pin (`util::pin_now`).
fn now() -> Option<Timestamp> {
    Timestamp::from_second(i64::try_from(crate::util::now_secs()).ok()?).ok()
}

/// How long ago `at` was, in words.
pub(super) fn since(at: std::time::SystemTime, zone: &TimeZone, locale: Locale) -> Option<String> {
    Some(ago(Timestamp::try_from(at).ok()?, now()?, zone, locale))
}

/// How long before `now` the time `at` was: "just now", "5 min ago",
/// "2 h ago", "yesterday", "3 days ago", "4 months ago", "2 years ago". The
/// days are `zone`'s. A time ahead of `now`, of a clock that runs fast, is
/// "today" or "tomorrow".
fn ago(at: Timestamp, now: Timestamp, zone: &TimeZone, locale: Locale) -> String {
    let seconds = now.as_second() - at.as_second();
    let count = |words: &str, n: i64| fill(words, &[("{n}", &number(locale, n))]);
    match seconds {
        -59..60 => return pgettext(locale, "date line", "just now").into_owned(),
        60..3_600 => return count(&gettext(locale, "{n} min ago"), seconds / 60),
        _ => {}
    }
    let then = at.to_zoned(zone.clone()).date();
    let today = now.to_zoned(zone.clone()).date();
    let days = then.since(today).map_or(0, |span| span.get_days());
    if days == 0 && seconds > 0 {
        return count(&gettext(locale, "{n} h ago"), seconds / 3_600);
    }
    if days >= -30 {
        return date_line::days_words(i64::from(days), locale);
    }
    let (years, months) = today.since((Unit::Year, then)).map_or((0, 0), |span| {
        (i64::from(span.get_years()), i64::from(span.get_months()))
    });
    let (words, n) = if years > 0 {
        let words = ngettext(locale, "{count} year ago", "{count} years ago", years);
        (words, years)
    } else {
        let words = ngettext(locale, "{count} month ago", "{count} months ago", months);
        (words, months)
    };
    words.replace("{count}", &number(locale, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_long_ago_goes_from_minutes_to_years() {
        let zone = TimeZone::get("America/New_York").unwrap();
        // 10:00 in New York.
        let now: Timestamp = "2026-12-14T15:00:00Z".parse().unwrap();
        for (at, said) in [
            ("2026-12-14T15:00:00Z", "just now"),
            ("2026-12-14T14:59:01Z", "just now"),
            ("2026-12-14T14:59:00Z", "1 min ago"),
            ("2026-12-14T14:00:01Z", "59 min ago"),
            ("2026-12-14T14:00:00Z", "1 h ago"),
            // Midnight in New York, and a second before it.
            ("2026-12-14T05:00:00Z", "10 h ago"),
            ("2026-12-14T04:59:59Z", "yesterday"),
            ("2026-12-11T15:00:00Z", "3 days ago"),
            ("2026-11-14T15:00:00Z", "30 days ago"),
            ("2026-11-13T15:00:00Z", "1 month ago"),
            ("2026-01-14T15:00:00Z", "11 months ago"),
            ("2025-12-14T15:00:00Z", "1 year ago"),
            ("2022-02-22T19:22:22Z", "4 years ago"),
            // A clock that runs fast.
            ("2026-12-14T15:00:59Z", "just now"),
            ("2026-12-14T15:05:00Z", "today"),
            ("2026-12-15T15:00:00Z", "tomorrow"),
        ] {
            let at = at.parse().unwrap();
            assert_eq!(ago(at, now, &zone, Locale::English), said, "{at}");
        }
    }
}
