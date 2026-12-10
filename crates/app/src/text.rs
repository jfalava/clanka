//! How numbers, times and outcomes read: the words `clanka doctor` prints,
//! and times in UTC, as the log takes them back.

use clanka_protocol::model::{Deletion, Ended, Rollback, Session};

/// Milliseconds since the epoch, now.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The civil date of a day count since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn parts(at: i64) -> (i64, u32, u32, i64, i64, i64) {
    let secs = at.div_euclid(1000);
    let (y, mo, d) = civil(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    (y, mo, d, t / 3600, t % 3600 / 60, t % 60)
}

/// `YYYY-MM-DDTHH:MM:SS` in UTC: what `clanka doctor log` prints and
/// `clanka doctor rollback --to` reads.
pub fn utc(at: i64) -> String {
    let (y, mo, d, h, mi, s) = parts(at);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}")
}

/// A time to read: `2026-11-30 14:05 UTC`.
pub fn when(at: i64) -> String {
    let (y, mo, d, h, mi, _) = parts(at);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02} UTC")
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A time to scan in a list, in UTC: `2 Dec, 07:00`, with the year when it is not this one.
pub fn short(at: i64, now: i64) -> String {
    let (y, mo, d, h, mi, _) = parts(at);
    let month = MONTHS[mo as usize - 1];
    if y == parts(now).0 {
        format!("{d} {month}, {h:02}:{mi:02}")
    } else {
        format!("{d} {month} {y}, {h:02}:{mi:02}")
    }
}

/// A write's payload as words: `{"kind": "open_thread", "ids": [3, 7]}` reads
/// `kind open thread · ids 3, 7`.
pub fn details(payload: &serde_json::Value) -> String {
    use serde_json::Value;
    fn one(v: &Value) -> String {
        match v {
            Value::String(s) => words(s),
            Value::Array(items) => items.iter().map(one).collect::<Vec<_>>().join(", "),
            Value::Null => "none".into(),
            other => other.to_string(),
        }
    }
    match payload {
        Value::Object(fields) => fields
            .iter()
            .map(|(k, v)| format!("{} {}", words(k), one(v)))
            .collect::<Vec<_>>()
            .join(" · "),
        other => one(other),
    }
}

pub fn day(at: i64) -> String {
    let (y, mo, d, ..) = parts(at);
    format!("{y:04}-{mo:02}-{d:02}")
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A mood or feeling with its sign: `+0.4`, `−0.2`.
pub fn signed(v: f64) -> String {
    let sign = if v > 0.0 {
        "+"
    } else if v < 0.0 {
        "−"
    } else {
        ""
    };
    format!("{sign}{:.1}", v.abs())
}

/// A type or action as words: `open_thread` reads `open thread`.
pub fn words(name: &str) -> String {
    name.replace('_', " ")
}

/// A ledger line's ID as `clanka lore show` prints it and `lore.strike` takes it.
/// By characters: the ID is the other machine's data.
pub fn short_id(line: &str) -> &str {
    let from = line.char_indices().rev().nth(7).map_or(0, |(at, _)| at);
    &line[from..]
}

pub fn numbers(ids: &[i64]) -> String {
    ids.iter()
        .map(|id| format!("#{id}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A database's size: in KB under a megabyte, so a small one is not "0.0 MB".
pub fn megabytes(bytes: u64) -> String {
    if bytes < 1_048_576 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    }
}

/// What a download of the embedding model fetched, in a sentence.
pub fn fetched(m: &clanka_protocol::model::ModelFetched) -> String {
    match m.fetched.len() {
        0 => format!("Every file of {} was already here and whole.", m.model),
        n => format!("Downloaded {} of {}.", plural(n, "file", "files"), m.model),
    }
}

/// A fact's value as one line.
pub fn fact(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// What a rollback does, in the words `clanka doctor rollback` prints.
pub fn rollback_summary(r: &Rollback) -> String {
    format!(
        "{} removed, {} restored to their earlier text, {} reopened or made hot again, {} dropped",
        plural(r.removed.len(), "memory", "memories"),
        r.restored.len(),
        plural(r.reopened.len(), "thread", "threads"),
        plural(
            r.state_rows,
            "mood, note and section entry",
            "mood, note and section entries"
        ),
    )
}

pub fn deleted_summary(count: usize, d: &Deletion) -> (String, Vec<String>) {
    let them = if count == 1 { "it" } else { "them" };
    let summary = if d.turns.is_empty() {
        format!(
            "Deleted {}. No turn left the transcript with {them}.",
            plural(count, "memory", "memories")
        )
    } else {
        format!(
            "Deleted {} and {} only {} cited.",
            plural(count, "memory", "memories"),
            plural(d.turns.len(), "turn", "turns"),
            if count == 1 { "it" } else { "they" }
        )
    };
    let mut notes = Vec::new();
    if !d.restored.is_empty() {
        notes.push(format!(
            "Current again, now that what replaced {} is gone: {}.",
            if d.restored.len() == 1 { "it" } else { "them" },
            numbers(&d.restored)
        ));
    }
    notes.extend(still_held(&d.snapshots));
    (summary, notes)
}

/// The snapshots that still hold deleted memories, which a delete leaves.
pub fn still_held(snapshots: &[String]) -> Option<String> {
    if snapshots.is_empty() {
        return None;
    }
    let times: Vec<String> = snapshots.iter().map(|n| snapshot_time(n)).collect();
    Some(format!(
        "Still in {}, of {} UTC, which a delete leaves as {}: delete {} on the Doctor tab to \
         be rid of {} for good.",
        plural(snapshots.len(), "snapshot", "snapshots"),
        times.join(", "),
        if snapshots.len() == 1 {
            "it is"
        } else {
            "they are"
        },
        if snapshots.len() == 1 { "it" } else { "them" },
        if snapshots.len() == 1 {
            "what it holds"
        } else {
            "what they hold"
        },
    ))
}

/// When a snapshot was taken, from its name (`<ms>-<reason>.db`), in UTC.
pub fn snapshot_time(name: &str) -> String {
    name.split('-')
        .next()
        .and_then(|ms| ms.parse().ok())
        .map_or_else(|| name.to_owned(), utc)
}

pub fn ended_summary(e: &Ended) -> &'static str {
    match e.ended {
        Session::Dream => "Dropped the open dream; nothing of it is kept.",
        Session::Conversation => "Ended the open conversation. The next message starts a new one.",
        Session::None => "No conversation was open.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_reads_as_the_log_prints_it() {
        assert_eq!(utc(0), "1970-01-01T00:00:00");
        // 2024-02-29T23:59:58.999Z, a leap day.
        assert_eq!(utc(1_709_251_198_999), "2024-02-29T23:59:58");
        assert_eq!(utc(1_796_169_600_000), "2026-12-02T00:00:00");
    }
}
