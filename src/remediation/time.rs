//! Time as the API server writes it and as the record carries it: UTC to the second,
//! `YYYY-MM-DDTHH:MM:SSZ`, the `Time` of 0008 point 2. Formatted and parsed with `std` only.
//!
//! Nothing here reads a clock: the caller passes `now`.

use std::{error, fmt, io};

/// One hour, in seconds: the namespace's and the cluster's budget window (0006 §9).
pub const HOUR: u64 = 3_600;

/// Six hours, in seconds: the fingerprint's budget window (0006 §9), the age past which an
/// Incident is not decided (0008 point 3), and the age under which the sweep deletes nothing
/// (0008 point 8).
pub const SIX_HOURS: u64 = 6 * HOUR;

/// One day, in seconds.
pub const DAY: u64 = 24 * HOUR;

/// The last second a [`Time`] holds, 9999-12-31T23:59:59Z: the largest four-digit year.
const MAX_UNIX: u64 = 253_402_300_799;

/// The error of a wall clock read outside [`Time`]'s years, whoever read it.
#[derive(Debug)]
struct OutOfRange;

impl fmt::Display for OutOfRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the wall clock is outside the years 1970 to 9999")
    }
}

impl error::Error for OutOfRange {}

/// The error a caller returns when the wall clock it read is outside the years 1970 to 9999.
pub fn clock_out_of_range() -> io::Error {
    io::Error::other(OutOfRange)
}

/// Whether `error` is [`clock_out_of_range`]'s, not a failed write.
pub fn is_clock_out_of_range(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<OutOfRange>())
}

/// A time in whole seconds since 1970-01-01T00:00:00Z, from 1970 to the end of 9999.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Time(u64);

impl Time {
    /// The time `seconds` after 1970-01-01T00:00:00Z, if it is before the year 10000.
    pub fn from_unix(seconds: u64) -> Option<Time> {
        (seconds <= MAX_UNIX).then_some(Time(seconds))
    }

    /// Seconds since 1970-01-01T00:00:00Z.
    pub fn unix(self) -> u64 {
        self.0
    }

    /// Parses exactly `YYYY-MM-DDTHH:MM:SSZ`: 20 characters, a real calendar date from 1970, no
    /// leap second, no fraction and no other offset.
    pub fn parse(text: &str) -> Option<Time> {
        let b = text.as_bytes();
        if b.len() != 20
            || b[4] != b'-'
            || b[7] != b'-'
            || b[10] != b'T'
            || b[13] != b':'
            || b[16] != b':'
            || b[19] != b'Z'
        {
            return None;
        }
        let number = |from: usize, to: usize| -> Option<u64> {
            b[from..to].iter().try_fold(0u64, |value, &c| {
                c.is_ascii_digit().then(|| value * 10 + u64::from(c - b'0'))
            })
        };
        let year = number(0, 4)?;
        let month = number(5, 7)?;
        let day = number(8, 10)?;
        let hour = number(11, 13)?;
        let minute = number(14, 16)?;
        let second = number(17, 19)?;
        if year < 1970
            || !(1..=12).contains(&month)
            || day == 0
            || day > days_in_month(year, month)
            || hour > 23
            || minute > 59
            || second > 59
        {
            return None;
        }
        let days = days_from_civil(year, month, day);
        Time::from_unix(days * DAY + hour * HOUR + minute * 60 + second)
    }

    /// Seconds from `earlier` to `self`, or `None` when `earlier` is after `self`.
    pub(crate) fn since(self, earlier: Time) -> Option<u64> {
        self.0.checked_sub(earlier.0)
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = civil_from_days(self.0 / DAY);
        let seconds = self.0 % DAY;
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            seconds / HOUR,
            seconds % HOUR / 60,
            seconds % 60
        )
    }
}

fn is_leap(year: u64) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn days_in_month(year: u64, month: u64) -> u64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 of a date from 1970 on, in the proleptic Gregorian calendar (Howard
/// Hinnant's `days_from_civil`, unsigned because the year is at least 1970).
fn days_from_civil(year: u64, month: u64, day: u64) -> u64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y / 400;
    let year_of_era = y - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The date of a day since 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}
