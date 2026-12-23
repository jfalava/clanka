//! Times as the command line writes and reads them.

use anyhow::{Context, Result, bail};
use clanka_core::context::date;

pub fn now() -> i64 {
    use clanka_core::deps::{Clock, SystemClock};
    SystemClock.now_ms()
}

const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// A timestamp as the log prints it and `when` reads it back: UTC, to the second.
pub fn date_time(ms: i64) -> String {
    let of_day = ms.rem_euclid(DAY);
    format!(
        "{}T{:02}:{:02}:{:02}",
        date(ms),
        of_day / HOUR,
        of_day % HOUR / MINUTE,
        of_day % MINUTE / SECOND
    )
}

/// Milliseconds since the epoch for a `WHEN` argument: `45m`, `6h` or `2d`
/// before `now`, or a UTC date with an optional time.
pub fn when(text: &str, now: i64) -> Result<i64> {
    let text = text.trim();
    let bad =
        || format!("{text:?} is not a time: use 2026-03-09T14:30:05, 2026-03-09 or an age like 6h");
    if let Some((unit, amount)) = text
        .char_indices()
        .last()
        .map(|(i, unit)| (unit, &text[..i]))
        && let Some(unit) = match unit {
            'm' => Some(MINUTE),
            'h' => Some(HOUR),
            'd' => Some(DAY),
            _ => None,
        }
    {
        let amount: i64 = amount.parse().ok().filter(|n| *n >= 0).with_context(bad)?;
        return Ok(now - amount.checked_mul(unit).with_context(bad)?);
    }

    let (day, time) = match text.split_once(['T', ' ']) {
        Some((day, time)) => (day, time),
        None => (text, "00:00:00"),
    };
    let numbers = |text: &str, separator: char| -> Option<Vec<i64>> {
        text.split(separator)
            .map(|part| part.parse::<i64>().ok().filter(|n| *n >= 0))
            .collect()
    };
    let day = numbers(day, '-').with_context(bad)?;
    let time = numbers(time, ':').with_context(bad)?;
    let (&[year, month, day], [hour, minute, rest @ ..]) = (&day[..], &time[..]) else {
        bail!(bad());
    };
    let second = match rest {
        [] => 0,
        [second] => *second,
        _ => bail!(bad()),
    };
    // Past year 9999 the arithmetic below would overflow.
    if !(0..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || *hour > 23
        || *minute > 59
        || second > 59
    {
        bail!(bad());
    }
    // A civil date to days since the epoch (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let ms = days * DAY + hour * HOUR + minute * MINUTE + second * SECOND;
    // 2026-02-31 is not a day: it must read back as itself.
    if date(ms) != format!("{year:04}-{month:02}-{day:02}") {
        bail!(bad());
    }
    Ok(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_the_log_prints_reads_back_as_itself() {
        let now = 1_794_268_800_000 + 14 * HOUR + 30 * MINUTE + 5 * SECOND + 123;
        assert_eq!(date_time(now), "2026-11-10T14:30:05");
        assert_eq!(when(&date_time(now), 0).unwrap(), now - 123);
        assert_eq!(when("2026-11-10", 0).unwrap(), 1_794_268_800_000);
        assert_eq!(
            when("2026-11-10 14:30", 0).unwrap(),
            1_794_268_800_000 + 14 * HOUR + 30 * MINUTE
        );
        assert_eq!(when("2024-02-29", 0).unwrap(), 1_709_164_800_000);
        assert_eq!(when("1970-01-01T00:00:00", 0).unwrap(), 0);

        assert_eq!(when("45m", now).unwrap(), now - 45 * MINUTE);
        assert_eq!(when("6h", now).unwrap(), now - 6 * HOUR);
        assert_eq!(when("2d", now).unwrap(), now - 2 * DAY);

        for bad in [
            "",
            "soon",
            "d",
            "-2d",
            "2w",
            "2026-02-31",
            "2025-02-29",
            "2026-13-01",
            "2026-11-10T24:00",
            "2026-11-10T10",
            "2026-11",
            "10:30",
        ] {
            assert!(when(bad, now).is_err(), "{bad:?} was read as a time");
        }
    }
}
