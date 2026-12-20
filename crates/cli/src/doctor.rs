//! `clanka doctor`: the tools for when a companion's memory goes wrong. Look
//! with `log` and `check-facts`, freeze, then repair with `rollback`, `delete`
//! or `reinterpret`; `reembed` moves a companion to another embedding model.

use anyhow::{Context, Result, bail};
use clanka::setup::{self, Config, Paths, SharedEmbedder};
use clanka::status;
use clanka_core::context::date;
use clanka_core::snapshot::Reason;
use clanka_protocol::model::Session;
use clap::Subcommand;
use std::path::{Path, PathBuf};

use crate::{SOUL_HELP, actions};

const WHEN_HELP: &str = "A time in UTC as `clanka doctor log` prints it (2026-03-09T14:30:05, \
    2026-03-09T14:30 or 2026-03-09), or how long ago: 45m, 6h, 2d";

#[derive(Subcommand)]
pub enum DoctorCommand {
    /// Stop every write to the memory while the doctor works.
    ///
    /// Takes effect at once in every process that has the companion open, and nothing
    /// said meanwhile is recorded or remembered: `clanka chat` stops, a Hermes turn is
    /// answered with a note that memory is frozen instead of by the model, and an MCP
    /// host, which calls its model itself, is told to answer without memory. Sending the
    /// soul's doctor_token in a chat does the same. Lasts until `clanka doctor unfreeze`.
    Freeze {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// Let writes through again.
    ///
    /// Lifts a freeze from `clanka doctor freeze` or from the doctor token.
    Unfreeze {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// End the open conversation without sleeping on it.
    ///
    /// For a conversation that was left open and would otherwise run into the next one,
    /// tiring the companion with what was said in it: the next message starts a new
    /// session. Memories already written from its exchanges stay; there is no night for
    /// it (no episode, drift or thread escalation). An open dream is dropped with nothing
    /// kept. Works frozen or not, and does nothing when no conversation is open.
    #[command(after_long_help = "Example:\n  \
        clanka doctor end-session ~/.config/clanka/souls/<id>.md")]
    EndSession {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// Print every write to the memory since a point in time, oldest first.
    ///
    /// One line per write: when (UTC), who (writer, sleep, doctor, cli), what, and the
    /// details. This is where you find the time to give `clanka doctor rollback`. Reads the
    /// log and changes nothing.
    #[command(after_long_help = "Example:\n  \
        clanka doctor log ~/.config/clanka/souls/<id>.md --since 2d")]
    Log {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        #[arg(long, default_value = "1d", value_name = "WHEN", help = WHEN_HELP)]
        since: String,
    },
    /// Put the memory back as it was at a point in time. Refuses unless frozen.
    ///
    /// Undoes every write logged at that time or later: memories written since are removed,
    /// memories changed since get their earlier text and level back, threads resolved since
    /// are open again and hot threads cooled since are hot again, and the mood, notes and soul sections return to what they were.
    /// Seared memories are never touched, and the transcript and the write log are kept, so
    /// nothing said is lost. The exchanges are not reflected on again. Check what will go
    /// with `clanka doctor log --since` the same time first; there is no undo.
    #[command(after_long_help = "Example:\n  \
        clanka doctor freeze ~/.config/clanka/souls/<id>.md\n  \
        clanka doctor log ~/.config/clanka/souls/<id>.md --since 6h\n  \
        clanka doctor rollback ~/.config/clanka/souls/<id>.md --to 2026-03-09T14:30:05\n  \
        clanka doctor unfreeze ~/.config/clanka/souls/<id>.md")]
    Rollback {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        #[arg(long, value_name = "WHEN", help = WHEN_HELP)]
        to: String,
    },
    /// List memories whose facts were never said in the turns they cite.
    ///
    /// A memory's facts (names, dates, places) must appear word for word in the turns it was
    /// written from. This lists every active memory with a fact that does not, or with facts
    /// and no turns to check them against: candidates for `clanka doctor delete` or
    /// `reinterpret`. Reads the memory and changes nothing.
    #[command(after_long_help = "Example:\n  \
        clanka doctor check-facts ~/.config/clanka/souls/<id>.md")]
    CheckFacts {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// Have the companion re-read what was said and rewrite these memories. Refuses unless
    /// frozen.
    ///
    /// Needs the [model] in ~/.config/clanka/config.toml. For each memory the model gets
    /// the turns it was written from and writes how the companion sees it now; the old text
    /// stays in the memory's history. Seared memories and memories that cite no turns are
    /// refused. IDs are the #numbers `clanka memories` prints.
    #[command(after_long_help = "Example:\n  \
        clanka doctor reinterpret ~/.config/clanka/souls/<id>.md 12 15")]
    Reinterpret {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        /// The memories to re-read, as `clanka memories` numbers them.
        #[arg(required = true, value_name = "ID")]
        ids: Vec<i64>,
    },
    /// Delete memories for good, with the turns only they cite.
    ///
    /// Irreversible. Removes each memory, its history and the turns no other memory cites,
    /// so what was said is gone from the transcript too. Snapshots taken since still hold
    /// it: it names them, and `delete-snapshot` deletes each. Works on seared memories,
    /// frozen or not. If a memory had replaced an older one, the older one is current again. When
    /// one of the IDs is not there, nothing is deleted. IDs are the #numbers `clanka
    /// memories` prints.
    #[command(after_long_help = "Example:\n  \
        clanka doctor delete ~/.config/clanka/souls/<id>.md 12")]
    Delete {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        /// The memories to delete, as `clanka memories` numbers them.
        #[arg(required = true, value_name = "ID")]
        ids: Vec<i64>,
    },
    /// Rebuild every memory's vector with the embedding model in config.toml.
    ///
    /// For after changing `[embedding] model`: the companion refuses to open until its
    /// vectors come from the configured model. All vectors are replaced at once or not at
    /// all. It can take a while: with nomic on a 4-core ARM server, 570 memories took 9
    /// minutes. A process that had the companion open (a Hermes gateway, `clanka mcp`)
    /// still holds the old model; its turns fail until you restart it. Does the work
    /// again, harmlessly, if the model did not change.
    #[command(
        after_long_help = "Example, after setting [embedding] model = \"multilingual\":\n  \
        clanka embedding\n  \
        clanka doctor reembed ~/.config/clanka/souls/<id>.md"
    )]
    Reembed {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// Take a snapshot of the whole memory now, to go back to with `restore`.
    ///
    /// A copy of the companion's database, encrypted under its own key, in
    /// <data dir>/snapshots/<id>/. One taken here is kept until you delete it; the ones
    /// tidy and a restore take are pruned to `[snapshots] keep` in config.toml. The
    /// soul.md is not part of a snapshot. Works frozen or not, while anything writes.
    #[command(after_long_help = "Example:\n  \
        clanka doctor snapshot ~/.config/clanka/souls/<id>.md")]
    Snapshot {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// List the companion's snapshots, newest first: name, when (UTC), why and size.
    ///
    /// Why is manual (taken by hand), tidy (before tidy rebuilt vectors or slept), restore
    /// (what a restore replaced) or export (an export's database, kept when it was
    /// deleted). Opens no database.
    Snapshots {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// Delete one snapshot for good.
    DeleteSnapshot {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        /// The snapshot's name, as `clanka doctor snapshots` lists it.
        name: String,
    },
    /// Put the whole memory back as a snapshot holds it. Refuses unless frozen.
    ///
    /// Everything written since the snapshot goes: memories, the transcript, the mood and
    /// every repair. A snapshot of the present is taken first, so a restore can be undone
    /// by restoring that one. The soul.md is not touched. Every process that has the
    /// companion open (a Hermes gateway, `clanka chat`, `clanka mcp`) answers nothing from
    /// it until it is started again; `clanka hermes restart` restarts the gateway. The
    /// companion stays frozen afterwards.
    #[command(after_long_help = "Example:\n  \
        clanka doctor snapshots ~/.config/clanka/souls/<id>.md\n  \
        clanka doctor freeze ~/.config/clanka/souls/<id>.md\n  \
        clanka doctor restore ~/.config/clanka/souls/<id>.md 1796420000000-manual.db\n  \
        clanka doctor unfreeze ~/.config/clanka/souls/<id>.md")]
    Restore {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        /// The snapshot's name, as `clanka doctor snapshots` lists it.
        name: String,
    },
    /// Delete every stored memory, seared ones included. Refuses unless frozen.
    ///
    /// Irreversible. Deletes every memory, the whole transcript, the mood, the soul
    /// sections the companion wrote and every session, so the companion starts blank, and
    /// then its snapshots, which hold all of it. The soul.md, the database key and the
    /// write log, which records only that deletes happened, are kept. If some memories
    /// refuse to delete, it lists them, keeps the transcript, sessions and snapshots and
    /// exits non-zero; run it again once they are fixed. The companion stays frozen
    /// afterwards.
    DeleteAll {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
}

impl DoctorCommand {
    /// The command as diagnostics name it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Freeze { .. } => "doctor freeze",
            Self::Unfreeze { .. } => "doctor unfreeze",
            Self::EndSession { .. } => "doctor end-session",
            Self::Log { .. } => "doctor log",
            Self::Rollback { .. } => "doctor rollback",
            Self::CheckFacts { .. } => "doctor check-facts",
            Self::Reinterpret { .. } => "doctor reinterpret",
            Self::Delete { .. } => "doctor delete",
            Self::Reembed { .. } => "doctor reembed",
            Self::Snapshot { .. } => "doctor snapshot",
            Self::Snapshots { .. } => "doctor snapshots",
            Self::DeleteSnapshot { .. } => "doctor delete-snapshot",
            Self::Restore { .. } => "doctor restore",
            Self::DeleteAll { .. } => "doctor delete-all",
        }
    }
}

pub fn run(paths: &Paths, command: DoctorCommand) -> Result<()> {
    // The doctor opens the companion without a model, except to re-read memories.
    let open = |soul: &Path| setup::open(paths, soul, SharedEmbedder::load(paths)?, None);
    match command {
        DoctorCommand::Freeze { soul } => {
            actions::freeze(&mut open(&soul)?, true)?;
            clanka::ui::success(&format!(
                "Frozen {}. Nothing writes to its memory until you unfreeze.",
                soul.display()
            ));
        }
        DoctorCommand::Unfreeze { soul } => {
            let mut companion = open(&soul)?;
            let ooc = companion.out_of_character()?.is_some();
            actions::freeze(&mut companion, false)?;
            clanka::ui::success(&format!(
                "Unfrozen {}. Writes go through again.{}",
                soul.display(),
                if ooc {
                    " That ended the stretch out of character: its Hermes chat never goes back \
                     to the roleplay."
                } else {
                    ""
                }
            ));
        }
        DoctorCommand::EndSession { soul } => {
            match actions::end_session(&mut open(&soul)?)?.ended {
                Session::Dream => clanka::ui::success(&format!(
                    "Dropped the open dream of {}; nothing of it is kept.",
                    soul.display()
                )),
                Session::Conversation => clanka::ui::success(&format!(
                    "Ended the open conversation of {}. The next message starts a new one.",
                    soul.display()
                )),
                Session::None => {
                    clanka::ui::print(&format!("{} has no conversation open.", soul.display()))
                }
            }
        }
        DoctorCommand::Log { soul, since } => {
            let since = when(&since, now())?;
            let entries = actions::log(&open(&soul)?, Some(since))?;
            for e in &entries {
                let target = match e.target_id {
                    Some(id) => format!("{} #{id}", e.target),
                    None => e.target.clone(),
                };
                clanka::ui::print(&format!(
                    "{}  {}  {}  {target}  {}",
                    date_time(e.created_at),
                    e.actor,
                    e.action,
                    e.payload
                ));
            }
            clanka::ui::print(&format!(
                "{} writes since {} UTC.",
                entries.len(),
                date_time(since)
            ));
        }
        DoctorCommand::Rollback { soul, to } => {
            let to = when(&to, now())?;
            let report = actions::rollback(&mut open(&soul)?, to, None)?;
            clanka::ui::success(&format!(
                "Rolled {} back to {} UTC: {} memories removed, {} restored to their earlier \
                 text, {} threads reopened or made hot again, {} mood, note and section entries dropped.",
                soul.display(),
                date_time(to),
                report.removed.len(),
                report.restored.len(),
                report.reopened.len(),
                report.state_rows
            ));
            if !report.kept_seared.is_empty() {
                clanka::ui::print(&format!(
                    "Seared memories are never rolled back; left as they are: {}.",
                    ids(&report.kept_seared)
                ));
            }
        }
        DoctorCommand::CheckFacts { soul } => {
            let issues = actions::check_facts(&open(&soul)?)?;
            for issue in &issues {
                match &issue.fact {
                    Some((key, value)) => clanka::ui::print(&format!(
                        "#{}: {key} = {value:?} was not said in the turns it cites",
                        issue.memory
                    )),
                    None => clanka::ui::print(&format!(
                        "#{}: has facts but cites no turns",
                        issue.memory
                    )),
                }
            }
            if issues.is_empty() {
                clanka::ui::print("Every fact was said in the turns its memory cites.");
            }
        }
        DoctorCommand::Reinterpret { soul, ids } => {
            let config = Config::load(paths)?;
            let Some(model) = &config.model_of(&soul)? else {
                bail!(
                    "no companion model configured to re-read the memories; add a [model] \
                     section to {}",
                    paths.config_file().display()
                );
            };
            let mut companion =
                setup::open(paths, &soul, SharedEmbedder::load(paths)?, Some(model))?;
            status::phase("Re-reading memories");
            status::session().count("model call");
            let reread = actions::reinterpret(&mut companion, &ids)?;
            status::quiet();
            for refused in &reread.refused {
                clanka::ui::print(&format!("  {refused}"));
            }
            let (done, failed) = (reread.rewritten, reread.refused.len());
            clanka::ui::print(&format!(
                "Re-read {done} of {} memories in {} model calls.",
                ids.len(),
                reread.model_calls
            ));
            status::summary(&format!("Re-read {done} of {} memories", ids.len()));
            if done < ids.len() {
                bail!(
                    "{} memories were not rewritten ({failed} refused calls); run it again \
                     for those",
                    ids.len() - done
                );
            }
        }
        DoctorCommand::Delete { soul, ids: doomed } => {
            // All of them or none: one that is not there refuses before any goes.
            let deleted = actions::delete(&mut open(&soul)?, &doomed)?;
            let restored = match &deleted.restored[..] {
                [] => String::new(),
                [one] => format!("; #{one}, which one of them had replaced, is current again"),
                many => format!(
                    "; {}, which they had replaced, are current again",
                    ids(many)
                ),
            };
            clanka::ui::success(&format!(
                "Deleted {} and {} turns only they cited{restored}.",
                ids(&doomed),
                deleted.turns.len()
            ));
            if let Some(held) = still_held(&deleted.snapshots) {
                clanka::ui::warning(&held);
            }
        }
        DoctorCommand::Reembed { soul } => {
            let embedder = SharedEmbedder::load(paths)?;
            status::phase("Rebuilding the vectors");
            let rebuilt = actions::reembed(
                |progress| setup::reembed(paths, &soul, embedder, progress),
                &mut |done, total| {
                    status::progress(done, total);
                    true
                },
            )?;
            status::quiet();
            status::summary("Rebuilt the vectors");
            clanka::ui::success(&format!(
                "Rebuilt the vectors of {} with {}.",
                soul.display(),
                rebuilt.model
            ));
            if rebuilt.changed {
                clanka::ui::print(
                    "Restart anything that has it open, such as the Hermes gateway (`clanka \
                     hermes restart`): until then its turns fail instead of mixing the two \
                     models.",
                );
            }
        }
        DoctorCommand::Snapshot { soul } => {
            let id = soul_id(&soul)?;
            let taken = actions::take_snapshot(paths, id, Reason::Manual)?
                .context("no snapshot was taken")?;
            clanka::ui::success(&format!(
                "Took snapshot {} of {} ({:.1} MB). `clanka doctor restore {} {}` goes back \
                 to it.",
                taken.name,
                soul.display(),
                mb(taken.bytes),
                soul.display(),
                taken.name
            ));
        }
        DoctorCommand::Snapshots { soul } => {
            let listed = actions::snapshots(paths, soul_id(&soul)?)?;
            for s in &listed {
                clanka::ui::print(&format!(
                    "{}  {}  {:<7}  {:.1} MB",
                    s.name,
                    date_time(s.taken_at),
                    s.reason.as_str(),
                    mb(s.bytes)
                ));
            }
            clanka::ui::print(&format!(
                "{} snapshots of {}.",
                listed.len(),
                soul.display()
            ));
        }
        DoctorCommand::DeleteSnapshot { soul, name } => {
            actions::snapshot_remove(paths, soul_id(&soul)?, &name)?;
            clanka::ui::success(&format!("Deleted snapshot {name} of {}.", soul.display()));
        }
        DoctorCommand::Restore { soul, name } => {
            let mut companion = open(&soul)?;
            let plan = actions::restore_plan(&companion, &name)?;
            let restored = actions::restore(paths, &mut companion, &name)?;
            clanka::ui::success(&format!(
                "Restored {} to snapshot {}, taken {} UTC: {} memories, {} turns and {} \
                 writes since are gone. What it replaced is snapshot {}. It stays frozen.",
                soul.display(),
                restored.from.name,
                date_time(restored.from.taken_at),
                plan.memories,
                plan.turns,
                plan.writes,
                restored.kept.name
            ));
            clanka::ui::print(
                "Restart anything that has it open, such as the Hermes gateway (`clanka hermes \
                 restart`): until then it answers nothing from it.",
            );
        }
        DoctorCommand::DeleteAll { soul } => delete_all(paths, open(&soul)?, &soul)?,
    }
    Ok(())
}

/// The companion ID in a soul.md, without opening its database.
fn soul_id(soul: &Path) -> Result<uuid::Uuid> {
    Ok(clanka_core::soul::Soul::load(soul)
        .with_context(|| format!("loading {}", soul.display()))?
        .traits
        .id)
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}

fn delete_all(paths: &Paths, mut companion: clanka_core::Companion, soul: &Path) -> Result<()> {
    if !companion.is_frozen()? {
        bail!(
            "{} is not frozen; run `clanka doctor freeze {}` first, so nothing writes \
             to the memory while it is deleted",
            soul.display(),
            soul.display()
        );
    }
    let report = companion.delete_all_memory()?;
    if report.failed.is_empty() {
        // They hold everything just deleted.
        let snapshots = clanka_core::snapshot::dir(&paths.data, companion.id());
        let removed = actions::snapshots(paths, companion.id())?.len();
        if snapshots.exists() {
            std::fs::remove_dir_all(&snapshots)
                .with_context(|| format!("deleting {}", snapshots.display()))?;
        }
        clanka::ui::success(&format!(
            "Deleted {} memories and {} turns, then {} leftover turns, {} sessions and {} \
             snapshots, from {}.",
            report.memories,
            report.turns,
            report.leftover_turns,
            report.sessions,
            removed,
            soul.display()
        ));
        return Ok(());
    }
    clanka::ui::print(&format!(
        "Deleted {} memories and {} turns from {}.",
        report.memories,
        report.turns,
        soul.display()
    ));
    for (id, why) in &report.failed {
        clanka::ui::print(&format!("  #{id}: {why}"));
    }
    bail!(
        "{} memories failed to delete, so the transcript and sessions were kept; \
         fix the failures and run `clanka doctor delete-all {}` again",
        report.failed.len(),
        soul.display()
    );
}

/// After a delete: the snapshots that still hold what it deleted, which it
/// leaves as they are.
fn still_held(snapshots: &[String]) -> Option<String> {
    let (one, names) = match snapshots {
        [] => return None,
        [one] => (true, one.clone()),
        many => (false, many.join(", ")),
    };
    Some(format!(
        "{} taken since still {} it: {names}. `clanka doctor delete-snapshot` deletes {} for \
         good.",
        if one { "A snapshot" } else { "Snapshots" },
        if one { "holds" } else { "hold" },
        if one { "it" } else { "each" },
    ))
}

fn ids(ids: &[i64]) -> String {
    ids.iter()
        .map(|id| format!("#{id}"))
        .collect::<Vec<_>>()
        .join(", ")
}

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
    fn a_delete_names_the_snapshots_that_still_hold_it() {
        assert_eq!(still_held(&[]), None);
        assert_eq!(
            still_held(&["1796420000000-tidy.db".into()]).unwrap(),
            "A snapshot taken since still holds it: 1796420000000-tidy.db. `clanka doctor \
             delete-snapshot` deletes it for good."
        );
        assert_eq!(
            still_held(&["b-tidy.db".into(), "a-manual.db".into()]).unwrap(),
            "Snapshots taken since still hold it: b-tidy.db, a-manual.db. `clanka doctor \
             delete-snapshot` deletes each for good."
        );
    }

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
