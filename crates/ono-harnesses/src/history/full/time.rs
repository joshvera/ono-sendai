//! The harnesses write each time as RFC 3339, and nothing else is read as one.

/// Milliseconds since 1970, in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

impl Timestamp {
    pub fn millis(self) -> i64 {
        self.0
    }

    /// Such as `2026-12-30T09:05:01.250Z` or with `+01:00`. None for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let (date, rest) = text.split_once('T')?;
        let mut date = date.split('-');
        let year = number(date.next()?, 4)?;
        let month = number(date.next()?, 2).filter(|month| (1..=12).contains(month))?;
        let day = number(date.next()?, 2)?;
        if date.next().is_some() || !(1..=days_in(year, month)).contains(&day) {
            return None;
        }
        let zone = rest.find(['Z', '+', '-'])?;
        let (time, zone) = rest.split_at(zone);
        let (time, fraction) = match time.split_once('.') {
            Some((time, fraction)) => (time, millis(fraction)?),
            None => (time, 0),
        };
        let mut time = time.split(':');
        let hour = number(time.next()?, 2).filter(|hour| *hour < 24)?;
        let minute = number(time.next()?, 2).filter(|minute| *minute < 60)?;
        // A leap second is the last one of its minute once more.
        let second = number(time.next()?, 2)
            .filter(|second| *second <= 60)?
            .min(59);
        if time.next().is_some() {
            return None;
        }
        let minutes = (days_before(year, month, day) * 24 + hour) * 60 + minute - offset(zone)?;
        Some(Self((minutes * 60 + second) * 1000 + fraction))
    }
}

/// Exactly so many digits.
fn number(text: &str, digits: usize) -> Option<i64> {
    let is_number = text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| text.parse().ok()).flatten()
}

fn millis(fraction: &str) -> Option<i64> {
    if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let digits = fraction.bytes().chain(std::iter::repeat(b'0')).take(3);
    Some(digits.fold(0, |sum, digit| sum * 10 + i64::from(digit - b'0')))
}

/// In minutes.
fn offset(zone: &str) -> Option<i64> {
    if zone == "Z" {
        return Some(0);
    }
    let sign = match zone.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (hours, minutes) = zone.get(1..)?.split_once(':')?;
    let hours = number(hours, 2).filter(|hours| *hours < 24)?;
    let minutes = number(minutes, 2).filter(|minutes| *minutes < 60)?;
    Some(sign * (hours * 60 + minutes))
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}
fn days_in(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
/// From 1970-01-01 to this day.
fn days_before(year: i64, month: i64, day: i64) -> i64 {
    // The leap days up to the end of a year, counted from year 0.
    let leaps = |year: i64| year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let years = (year - 1970) * 365 + leaps(year - 1) - leaps(1969);
    let months: i64 = (1..month).map(|month| days_in(year, month)).sum();
    years + months + day - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_read_to_the_millisecond_in_any_zone() {
        for (text, millis) in [
            ("1970-01-01T00:00:00Z", 0),
            ("1969-12-31T23:59:59.999Z", -1),
            ("2000-02-29T00:00:00Z", 951_782_400_000),
            ("2026-12-30T09:05:01.250Z", 1_798_621_501_250),
            ("2026-12-30T10:05:01.25+01:00", 1_798_621_501_250),
            ("2026-12-30T04:35:01.250999-04:30", 1_798_621_501_250),
            ("2016-12-31T23:59:60Z", 1_483_228_799_000),
        ] {
            let time = Timestamp::parse(text).map(Timestamp::millis);
            assert_eq!(time, Some(millis), "{text}");
        }
    }

    #[test]
    fn anything_else_is_no_time() {
        for text in [
            "",
            "T",
            "yesterday",
            "2026-12-30",
            "2026-12-30T09:05:01",
            "2026-12-30 09:05:01Z",
            "2026-12-30T09:05Z",
            "2026-12-30T09:05:01.Z",
            "2026-12-30T09:05:01.1x1Z",
            "2026-12-30T24:00:00Z",
            "2026-12-30T09:60:00Z",
            "2026-02-29T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-00-01T00:00:00Z",
            "2026-01-00T00:00:00Z",
            "-026-01-01T00:00:00Z",
            "+026-01-01T00:00:00Z",
            "99999-01-01T00:00:00Z",
            "2026-01-01T00:00:00Zulu",
            "2026-01-01T00:00:00Z01:00",
            "2026-01-01T00:00:00+0100",
            "2026-01-01T00:00:00+é1:00",
            "2026-01-01T00:00:00+99:00",
            "2026-01-01-01T00:00:00Z",
            "2026-01-01T00:00:00:00Z",
        ] {
            assert_eq!(Timestamp::parse(text), None, "{text}");
        }
    }
}
