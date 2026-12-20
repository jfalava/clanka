//! `clanka tidy`: the routine chores over every companion and the lore. It
//! reports by default; `--apply` does what needs no model and no decision,
//! `--sleep` the nights left unslept and `--strike-repeats` strikes lines.
//! Anything that needs a decision is only reported, with the command to run.
//! `--unattended` is for a scheduler: the chores a running host doesn't
//! notice, and the report to a file instead of the terminal.
//!
//! The report is data ([`TidyReport`]): the terminal prints it with [`text`],
//! and `clanka rpc` sends it to the app, which words each chore itself.

use crate::doctor::now;
use anyhow::{Context, Result};
use clanka::diagnostics::{Log, error_code};
use clanka::setup::{self, Config, Paths, SharedEmbedder};
use clanka::status;
use clanka_core::diagnostics::{Event, Recorder, ms_since};
use clanka_core::lore::{KEEPER_AFTER, Kind, Line};
use clanka_core::soul::Soul;
use clanka_core::{Companion, Lore, PersonaStatus};
use clanka_protocol::model::{
    Chore, ChoreState, Snapshot, TidyHead, TidyReport, TidySection, TidyStep,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use uuid::Uuid;

/// A conversation open longer than this is reported.
const STALE_DAYS: i64 = 3;

/// Free pages and write-ahead log worth compacting, in bytes.
const COMPACT_AT: u64 = 1024 * 1024;

pub struct Asked {
    pub soul: Option<PathBuf>,
    pub apply: bool,
    pub sleep: bool,
    pub strike_repeats: bool,
    /// For a scheduler: only the chores that can't break a host that has the
    /// companion open, the report to `tidy.log`, and success whatever it found.
    pub unattended: bool,
}

impl Asked {
    /// Writing queued lore lines and compacting: safe while a host runs.
    fn tends(&self) -> bool {
        self.apply || self.unattended
    }
}

/// Where tidy runs: the terminal, or `clanka rpc` for the app.
pub trait Host {
    /// Whether the companion has a `[model]` to sleep with.
    fn has_model(&self, soul: &Path, id: Uuid) -> Result<bool>;
    /// The companion, caught up with the disk, on its model when `on_model`.
    fn open(&self, soul: &Path, id: Uuid, on_model: bool) -> Result<Arc<Mutex<Companion>>>;
    /// `Companion::reembed` on the model config.toml names.
    fn reembed(&self, soul: &Path, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<()>;
    /// A snapshot of the companion's database taken by tidy, without opening
    /// it; none with `[snapshots] keep = 0`.
    fn snapshot(&self, id: Uuid) -> Result<Option<Snapshot>>;
    /// False once tidy is to stop: asked between companions and in a rebuild.
    fn going(&self) -> bool;
    /// What tidy is doing now.
    fn phase(&self, doing: &str);
    /// How far along the phase is.
    fn progress(&self, done: usize, total: usize);
    /// The phase shown last is over.
    fn quiet(&self) {}
    /// The phase calls the companion's model.
    fn calling_model(&self) {}
}

/// The report as it is found. Each chore run is also noted in the
/// diagnostics log.
struct Found<'a> {
    sections: Vec<TidySection>,
    log: &'a dyn Recorder,
    unattended: bool,
    /// Whether a chore ran, so a cancel has something to answer.
    ran: bool,
    stopped: bool,
    /// The companion a snapshot was taken of last: one per companion per run.
    snapped: Option<Uuid>,
}

impl Found<'_> {
    /// Notes a chore that ran: how much it did, in its own unit, or the kind
    /// of error that stopped it.
    fn chore(
        &mut self,
        companion: Option<Uuid>,
        name: &'static str,
        started: Instant,
        done: u64,
        error: Option<&'static str>,
    ) {
        self.ran = true;
        self.log.record(
            companion,
            &Event::Chore {
                name,
                ms: ms_since(started),
                done,
                unattended: self.unattended,
                error,
            },
        );
    }

    /// Stops on a companion before anything was found about it: its section
    /// goes, so the report never shows it as clean.
    fn unlooked(&mut self) {
        self.stopped = true;
        self.sections.pop();
    }

    fn head(&mut self, head: TidyHead) {
        self.sections.push(TidySection {
            head,
            chores: Vec::new(),
        });
    }

    fn add(&mut self, chore: Chore) {
        self.sections
            .last_mut()
            .expect("a section is started before its chores")
            .chores
            .push(chore);
    }
}

/// Where `--unattended` writes its report, beside the diagnostics log.
pub fn log_file(paths: &Paths) -> PathBuf {
    paths.data.join("tidy.log")
}

/// The terminal's [`Host`]: the embedding model is loaded up front, and
/// status goes to the terminal.
struct Terminal<'a> {
    paths: &'a Paths,
    config: &'a Config,
    embedder: SharedEmbedder,
}

impl Host for Terminal<'_> {
    fn has_model(&self, soul: &Path, _: Uuid) -> Result<bool> {
        Ok(self.config.model_of(soul)?.is_some())
    }

    fn open(&self, soul: &Path, _: Uuid, on_model: bool) -> Result<Arc<Mutex<Companion>>> {
        let model = match on_model {
            true => self.config.model_of(soul)?,
            false => None,
        };
        let c = setup::open(self.paths, soul, self.embedder.clone(), model.as_ref())?;
        Ok(Arc::new(Mutex::new(c)))
    }

    fn reembed(&self, soul: &Path, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<()> {
        setup::reembed(self.paths, soul, self.embedder.clone(), progress).map(drop)
    }

    fn snapshot(&self, id: Uuid) -> Result<Option<Snapshot>> {
        crate::actions::take_snapshot(self.paths, id, clanka_core::snapshot::Reason::Tidy)
    }

    fn going(&self) -> bool {
        true
    }

    fn phase(&self, doing: &str) {
        status::phase(doing);
    }

    fn progress(&self, done: usize, total: usize) {
        status::progress(done, total);
    }

    fn quiet(&self) {
        status::quiet();
    }

    fn calling_model(&self) {
        status::session().count("model call");
    }
}

/// False when something is left for you to do, unless unattended.
pub fn run(paths: &Paths, asked: &Asked) -> Result<bool> {
    let config = Config::load(paths)?;
    let host = Terminal {
        paths,
        config: &config,
        embedder: SharedEmbedder::load(paths)?,
    };
    let log = Log::open(paths, &config);
    let found = crate::actions::tidy(paths, asked, &host, &log)?;
    let left = summary(&found);
    if asked.unattended {
        let file = log_file(paths);
        std::fs::write(
            &file,
            format!(
                "clanka tidy --unattended, {} UTC\n{}{left}\n",
                crate::doctor::date_time(now()),
                text(&found)
            ),
        )
        .with_context(|| format!("writing {}", file.display()))?;
        return Ok(true);
    }
    clanka::ui::print_lines(&text(&found));
    if found.left == 0 {
        clanka::ui::success(&left);
    } else {
        clanka::ui::print(&left);
    }
    Ok(found.left == 0)
}

/// Tidy's chores over `asked.soul`, or every companion and the lore. A cancel
/// before any chore ran is `Error::Cancelled`; after, the report so far.
pub fn report(
    paths: &Paths,
    asked: &Asked,
    host: &dyn Host,
    log: &dyn Recorder,
) -> Result<TidyReport> {
    let config = Config::load(paths)?;
    let souls = match &asked.soul {
        Some(soul) => vec![soul.clone()],
        None => paths.soul_files()?,
    };
    let mut found = Found {
        sections: Vec::new(),
        log,
        unattended: asked.unattended,
        ran: false,
        stopped: false,
        snapped: None,
    };
    let mut known = Vec::new();
    for soul in &paths.soul_files()? {
        if let Ok(s) = Soul::load(soul) {
            known.push(s.traits.id.to_string());
        }
    }
    let lore = config.lore(paths);
    let ids = lore.ids()?;
    for path in &souls {
        found.stopped = found.stopped || !host.going();
        if found.stopped {
            break;
        }
        companion(paths, host, path, &ids, asked, &mut found)?;
    }
    found.stopped = found.stopped || !host.going();
    if asked.soul.is_none() && !found.stopped {
        lore_pass(&lore, &known, asked, &mut found)?;
    }
    if found.stopped && !found.ran {
        return Err(clanka_core::Error::Cancelled.into());
    }
    let left = found
        .sections
        .iter()
        .flat_map(|section| &section.chores)
        .filter(|chore| chore.state() == ChoreState::Left)
        .count();
    Ok(TidyReport {
        sections: found.sections,
        left,
        stopped: found.stopped,
    })
}

fn companion(
    paths: &Paths,
    host: &dyn Host,
    path: &Path,
    ids: &[String],
    asked: &Asked,
    found: &mut Found,
) -> Result<()> {
    let soul = match Soul::load(path) {
        Ok(soul) => soul,
        Err(e) => {
            let soul = path.display().to_string();
            found.head(TidyHead::Unloaded { soul });
            found.add(Chore::DoesNotLoad {
                error: e.to_string(),
            });
            return Ok(());
        }
    };
    let (id, name) = (soul.traits.id, soul.traits.name.clone());
    found.head(TidyHead::Companion {
        id,
        name: name.clone(),
        soul: path.display().to_string(),
    });
    for warning in clanka::lint::lint(&soul).warnings {
        found.add(Chore::SoulLint { warning });
    }
    for grant in crate::lore::unmatched_grants(&soul, ids) {
        found.add(Chore::MissingGrant { grant });
    }
    if !paths.data.join(format!("{id}.db")).exists() {
        found.add(Chore::NeverOpened);
        return Ok(());
    }
    host.phase(&format!("Looking over {name}"));
    let can_sleep = asked.sleep && host.has_model(path, id)?;
    let handle = match host.open(path, id, can_sleep) {
        Ok(handle) => handle,
        // Cancelled as it opened: nobody looked at it.
        Err(_) if !host.going() => {
            found.unlooked();
            return Ok(());
        }
        Err(e) if code(&e) == Some("embedder_changed") => {
            if !asked.apply {
                found.add(Chore::StaleVectors);
                return Ok(());
            }
            if !snapshot_first(host, id, &name, found) {
                return Ok(());
            }
            host.phase(&format!("Rebuilding the vectors of {name}"));
            let started = Instant::now();
            let mut rebuilt = 0;
            let ran = host.reembed(path, &mut |done, total| {
                rebuilt = done;
                host.progress(done, total);
                host.going()
            });
            host.quiet();
            match ran {
                Ok(()) => {
                    found.chore(Some(id), "reembed", started, rebuilt as u64, None);
                    found.add(Chore::Rebuilt { memories: rebuilt });
                }
                Err(e) if code(&e) == Some("cancelled") => {
                    found.unlooked();
                    return Ok(());
                }
                Err(e) => {
                    found.chore(
                        Some(id),
                        "reembed",
                        started,
                        rebuilt as u64,
                        Some(error_code(&e)),
                    );
                    found.add(skipped(TidyStep::Rebuilding, &e));
                    // Its vectors are still the old model's: it opens no better.
                    return Ok(());
                }
            }
            match host.open(path, id, can_sleep) {
                Ok(handle) => handle,
                // The rebuild is done and reported; the rest is not.
                Err(_) if !host.going() => {
                    found.stopped = true;
                    return Ok(());
                }
                Err(e) => return Err(e),
            }
        }
        Err(e) if code(&e) == Some("sqlite_busy") => {
            found.add(skipped(TidyStep::Opening, &e));
            return Ok(());
        }
        Err(e) => {
            found.add(Chore::DoesNotOpen {
                error: format!("{e:#}"),
            });
            return Ok(());
        }
    };
    host.quiet();
    let mut c = handle
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    memory(&mut c, host, asked, can_sleep, found)
}

/// A snapshot of the companion before tidy rebuilds its vectors or sleeps,
/// once per run, reported as a note. False when it could not be taken: the
/// chore is skipped and reported, and nothing is changed without one.
fn snapshot_first(host: &dyn Host, id: Uuid, name: &str, found: &mut Found) -> bool {
    if found.snapped == Some(id) {
        return true;
    }
    host.phase(&format!("Taking a snapshot of {name}"));
    match host.snapshot(id) {
        Ok(taken) => {
            found.snapped = Some(id);
            if let Some(taken) = taken {
                found.add(Chore::Snapshot { name: taken.name });
            }
            true
        }
        Err(e) => {
            found.add(skipped(TidyStep::Snapshotting, &e));
            false
        }
    }
}

fn memory(
    c: &mut Companion,
    host: &dyn Host,
    asked: &Asked,
    can_sleep: bool,
    found: &mut Found,
) -> Result<()> {
    if let PersonaStatus::Changed { .. } = c.persona_status() {
        found.add(Chore::PersonaChanged);
    }
    if c.is_frozen()? {
        found.add(Chore::Frozen);
    }
    let facts = c.check_facts()?.len();
    if facts > 0 {
        found.add(Chore::UnsaidFacts { facts });
    }
    if let Some(session) = c.session_in_progress()?
        && let Some(at) = c.last_turn_at(session)?
    {
        let days = (now() - at) / (24 * 60 * 60 * 1000);
        if days >= STALE_DAYS {
            found.add(Chore::OpenConversation { days });
        }
    }
    let nights = c.unconsolidated()?.len();
    if nights > 0 {
        if asked.sleep && can_sleep {
            let name = c.soul().traits.name.clone();
            if !snapshot_first(host, c.id(), &name, found) {
                return Ok(());
            }
            host.phase("Sleeping on what ended");
            host.calling_model();
            let started = Instant::now();
            match c.consolidate() {
                Ok(done) => {
                    found.chore(Some(c.id()), "sleep", started, done.len() as u64, None);
                    found.add(Chore::Slept { nights: done.len() });
                }
                Err(e) => {
                    found.chore(Some(c.id()), "sleep", started, 0, Some(e.code()));
                    found.add(Chore::SleepFailed {
                        error: e.to_string(),
                    });
                }
            }
            host.quiet();
        } else if asked.sleep {
            found.add(Chore::NoModelToSleep { nights });
        } else {
            found.add(Chore::Unslept { nights });
        }
    }
    let queued = c.queued_lore()?;
    if queued > 0 {
        if asked.tends() && !c.is_frozen()? {
            let started = Instant::now();
            match c.flush_lore() {
                Ok(n) => {
                    found.chore(Some(c.id()), "flush_lore", started, n as u64, None);
                    found.add(Chore::Flushed { lines: n });
                }
                Err(e) => {
                    found.chore(Some(c.id()), "flush_lore", started, 0, Some(e.code()));
                    found.add(Chore::FlushFailed {
                        lines: queued,
                        error: e.to_string(),
                    });
                }
            }
        } else {
            found.add(Chore::QueuedLore { lines: queued });
        }
    }
    // Free pages only: the last handle to close folds the log back in anyway.
    let storage = c.storage()?;
    let spare = storage.free;
    if spare < COMPACT_AT {
        found.add(Chore::Size {
            bytes: storage.file,
        });
    } else if asked.tends() {
        host.phase("Compacting the database");
        let started = Instant::now();
        let before = storage.file + storage.wal;
        match c.compact() {
            Ok(after) => {
                let after = after.file + after.wal;
                let kb = before.saturating_sub(after) / 1024;
                found.chore(Some(c.id()), "compact", started, kb, None);
                found.add(Chore::Compacted { before, after });
            }
            Err(e) => {
                found.chore(Some(c.id()), "compact", started, 0, Some(e.code()));
                found.add(skipped(TidyStep::Compacting, &e.into()));
            }
        }
        host.quiet();
    } else {
        found.add(Chore::FreeSpace { bytes: spare });
    }
    Ok(())
}

fn lore_pass(lore: &Lore, known: &[String], asked: &Asked, found: &mut Found) -> Result<()> {
    found.head(TidyHead::Lore {
        dir: lore.dir.display().to_string(),
    });
    for problem in lore.problems()? {
        found.add(Chore::LoreLint {
            problem: problem.text,
        });
    }
    let repeated = lore.repeated_lines()?;
    if asked.strike_repeats && !repeated.is_empty() {
        let started = Instant::now();
        let mut by_entry: BTreeMap<&str, Vec<Line>> = BTreeMap::new();
        for r in &repeated {
            let mut strike = Line::new(Kind::Strike, "user", "", now());
            strike.line = Some(r.line.id);
            by_entry.entry(&r.entry).or_default().push(strike);
        }
        for (entry, strikes) in by_entry {
            lore.append(entry, &strikes, None)?;
        }
        let struck = repeated.len() as u64;
        found.chore(None, "strike_repeats", started, struck, None);
        found.add(Chore::StruckRepeats {
            lines: repeated.len(),
        });
    } else {
        for r in &repeated {
            found.add(Chore::Repeated {
                entry: r.entry.clone(),
                name: r.line.name.clone(),
                line: r.line.short(),
                earlier: r.earlier.short(),
            });
        }
    }
    for id in lore.ids()? {
        let Ok(Some(entry)) = lore.entry(&id) else {
            continue;
        };
        if entry.stub {
            found.add(Chore::Stub { entry: id.clone() });
        }
        if !entry.front.sealed && entry.unfolded() > KEEPER_AFTER {
            found.add(Chore::DigestDue {
                entry: id.clone(),
                lines: entry.unfolded(),
            });
        }
        let mut strangers: BTreeMap<&str, usize> = BTreeMap::new();
        for line in entry.view().lines {
            if line.by != "user" && !known.contains(&line.by) {
                *strangers.entry(&line.name).or_default() += 1;
            }
        }
        for (name, n) in strangers {
            found.add(Chore::Strangers {
                entry: id.clone(),
                name: name.to_owned(),
                lines: n,
            });
        }
    }
    Ok(())
}

fn code(error: &anyhow::Error) -> Option<&'static str> {
    error
        .downcast_ref::<clanka_core::Error>()
        .map(clanka_core::Error::code)
}

/// A step left undone; `error` stays empty when another process held the
/// database.
fn skipped(step: TidyStep, error: &anyhow::Error) -> Chore {
    let error = (code(error) != Some("sqlite_busy")).then(|| format!("{error:#}"));
    Chore::Skipped { step, error }
}

/// The report as the terminal and `tidy.log` show it, without its closing
/// line ([`summary`]).
pub fn text(report: &TidyReport) -> String {
    let mut out = String::new();
    for section in &report.sections {
        let shown = match &section.head {
            TidyHead::Companion { name, soul, .. } => {
                out += &format!("{name}  {soul}\n");
                soul
            }
            TidyHead::Unloaded { soul } => {
                out += &format!("{soul}\n");
                soul
            }
            TidyHead::Lore { dir } => {
                out += &format!("Lore  {dir}\n");
                dir
            }
        };
        for chore in &section.chores {
            let mark = match chore.state() {
                ChoreState::Left => '-',
                ChoreState::Done => '+',
                ChoreState::Note => '·',
            };
            out += &format!("  {mark} {}\n", line(chore, shown));
        }
    }
    out
}

/// The report's closing line.
pub fn summary(report: &TidyReport) -> String {
    match report.left {
        0 => "Nothing left to do.".to_owned(),
        n => format!("{n} things left for you."),
    }
}

/// A chore in words; `shown` is the soul.md of the companion it is about.
fn line(chore: &Chore, shown: &str) -> String {
    let mb = |b: &u64| *b as f64 / 1_048_576.0;
    match chore {
        Chore::DoesNotLoad { error } => format!("does not load: {error}"),
        Chore::SoulLint { warning } => format!("soul lint: {warning}"),
        Chore::MissingGrant { grant } => crate::lore::missing_grant(grant),
        Chore::NeverOpened => "never opened".to_owned(),
        Chore::Snapshot { name } => format!(
            "took snapshot {name} first: `clanka doctor restore {shown} {name}` goes back to it"
        ),
        Chore::StaleVectors => format!(
            "its vectors are from another embedding model: `--apply` rebuilds them \
             (or `clanka doctor reembed {shown}`)"
        ),
        Chore::Rebuilt { .. } => "rebuilt its vectors with the embedding model config.toml names; \
                                  restart anything that has it open, such as the Hermes gateway"
            .to_owned(),
        Chore::Skipped { step, error } => {
            let what = match step {
                TidyStep::Snapshotting => "taking a snapshot before changing it",
                TidyStep::Rebuilding => "rebuilding its vectors",
                TidyStep::Opening => "opening it",
                TidyStep::Compacting => "compacting the database",
            };
            match error {
                None => format!(
                    "skipped {what}: another process is writing to it, such as the Hermes \
                     gateway; run tidy again when it is idle"
                ),
                Some(error) if *step == TidyStep::Snapshotting => {
                    format!("{what} failed, so nothing was changed: {error}")
                }
                Some(error) => format!("{what} failed: {error}"),
            }
        }
        Chore::DoesNotOpen { error } => format!("does not open: {error}"),
        Chore::PersonaChanged => format!(
            "its persona changed since its memories were written: `clanka soul continue`, \
             `update` or `fork` {shown}"
        ),
        Chore::Frozen => format!(
            "frozen by the doctor: `clanka doctor unfreeze {shown}` when the repair is done"
        ),
        Chore::UnsaidFacts { facts } => format!(
            "{facts} facts were never said in the turns they cite: `clanka doctor check-facts \
             {shown}`"
        ),
        Chore::OpenConversation { days } => format!(
            "a conversation has been open since {days} days ago: sleep on it, or \
             `clanka doctor end-session {shown}`"
        ),
        Chore::Slept { nights } => format!("slept on {nights} nights"),
        Chore::SleepFailed { error } => format!("sleeping on the nights left failed: {error}"),
        Chore::NoModelToSleep { nights } => format!(
            "{nights} nights ended but were never slept on, and config.toml has no [model] \
             to sleep with"
        ),
        Chore::Unslept { nights } => format!(
            "{nights} nights ended but were never slept on: `--sleep` sleeps on them (model \
             calls)"
        ),
        Chore::Flushed { lines } => format!("wrote {lines} queued lore lines to their ledgers"),
        Chore::FlushFailed { lines, error } => {
            format!("{lines} lore lines wait to be written: {error}")
        }
        Chore::QueuedLore { lines } => {
            format!("{lines} lore lines wait to be written to their ledgers: `--apply` writes them")
        }
        Chore::Size { bytes } => format!("{:.1} MB of memory", mb(bytes)),
        Chore::FreeSpace { bytes } => format!(
            "{:.1} MB of the database is free space: `--apply` gives it back",
            mb(bytes)
        ),
        Chore::Compacted { before, after } => format!(
            "compacted the database from {:.1} MB to {:.1} MB",
            mb(before),
            mb(after)
        ),
        Chore::LoreLint { problem } => format!("lore lint: {problem}"),
        Chore::StruckRepeats { lines } => {
            format!("struck {lines} lines that repeat their writer's own")
        }
        Chore::Repeated {
            entry,
            name,
            line,
            earlier,
        } => format!(
            "{entry}: {name}'s [{line}] repeats their own [{earlier}]: `clanka lore strike \
             {entry} {line}`"
        ),
        Chore::Stub { entry } => format!(
            "{entry}: a companion started it and nobody wrote it: `clanka lore new {entry}`"
        ),
        Chore::DigestDue { entry, lines } => format!(
            "{entry}: {lines} lines since its last digest: `clanka lore redigest <soul> {entry}`"
        ),
        Chore::Strangers { entry, name, lines } => {
            format!("{entry}: {lines} lines by {name}, who is not on this machine")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{summary, text};
    use clanka_protocol::model::{Chore, TidyHead, TidyReport, TidySection, TidyStep};

    /// Every chore, printed as `tidy.rs` at 7267b70 wrote each line.
    #[test]
    fn the_report_prints_as_tidy_always_has() {
        let soul = "/s/nova.md";
        let companion = |chores| TidySection {
            head: TidyHead::Companion {
                id: uuid::Uuid::nil(),
                name: "Nova".into(),
                soul: soul.into(),
            },
            chores,
        };
        let busy = |step| Chore::Skipped { step, error: None };
        let failed = |step| Chore::Skipped {
            step,
            error: Some("disk full".into()),
        };
        let report = TidyReport {
            sections: vec![
                TidySection {
                    head: TidyHead::Unloaded {
                        soul: "/s/bad.md".into(),
                    },
                    chores: vec![Chore::DoesNotLoad {
                        error: "no frontmatter".into(),
                    }],
                },
                companion(vec![
                    Chore::SoulLint {
                        warning: "too short".into(),
                    },
                    Chore::MissingGrant {
                        grant: "places".into(),
                    },
                    Chore::NeverOpened,
                    Chore::StaleVectors,
                    Chore::Rebuilt { memories: 3 },
                    busy(TidyStep::Rebuilding),
                    failed(TidyStep::Rebuilding),
                    busy(TidyStep::Opening),
                    failed(TidyStep::Opening),
                    busy(TidyStep::Compacting),
                    failed(TidyStep::Compacting),
                    Chore::DoesNotOpen {
                        error: "wrong key".into(),
                    },
                    Chore::PersonaChanged,
                    Chore::Frozen,
                    Chore::UnsaidFacts { facts: 2 },
                    Chore::OpenConversation { days: 4 },
                    Chore::Slept { nights: 2 },
                    Chore::SleepFailed {
                        error: "offline".into(),
                    },
                    Chore::NoModelToSleep { nights: 2 },
                    Chore::Unslept { nights: 2 },
                    Chore::Flushed { lines: 5 },
                    Chore::FlushFailed {
                        lines: 5,
                        error: "read-only".into(),
                    },
                    Chore::QueuedLore { lines: 5 },
                    Chore::Size {
                        bytes: 3 * 1_048_576 / 2,
                    },
                    Chore::FreeSpace {
                        bytes: 2 * 1_048_576,
                    },
                    Chore::Compacted {
                        before: 3 * 1_048_576,
                        after: 1_048_576,
                    },
                ]),
                TidySection {
                    head: TidyHead::Lore {
                        dir: "/lore".into(),
                    },
                    chores: vec![
                        Chore::LoreLint {
                            problem: "bad id".into(),
                        },
                        Chore::StruckRepeats { lines: 2 },
                        Chore::Repeated {
                            entry: "harbor".into(),
                            name: "Ada".into(),
                            line: "0a1b2c3d".into(),
                            earlier: "4e5f6a7b".into(),
                        },
                        Chore::Stub {
                            entry: "lighthouse".into(),
                        },
                        Chore::DigestDue {
                            entry: "harbor".into(),
                            lines: 41,
                        },
                        Chore::Strangers {
                            entry: "harbor".into(),
                            name: "Zed".into(),
                            lines: 1,
                        },
                    ],
                },
            ],
            left: 30,
            stopped: false,
        };
        let expected = "\
/s/bad.md
  - does not load: no frontmatter
Nova  /s/nova.md
  - soul lint: too short
  · lore grants \"places\", which names no entry here
  · never opened
  - its vectors are from another embedding model: `--apply` rebuilds them (or `clanka doctor reembed /s/nova.md`)
  + rebuilt its vectors with the embedding model config.toml names; restart anything that has it open, such as the Hermes gateway
  - skipped rebuilding its vectors: another process is writing to it, such as the Hermes gateway; run tidy again when it is idle
  - rebuilding its vectors failed: disk full
  - skipped opening it: another process is writing to it, such as the Hermes gateway; run tidy again when it is idle
  - opening it failed: disk full
  - skipped compacting the database: another process is writing to it, such as the Hermes gateway; run tidy again when it is idle
  - compacting the database failed: disk full
  - does not open: wrong key
  - its persona changed since its memories were written: `clanka soul continue`, `update` or `fork` /s/nova.md
  - frozen by the doctor: `clanka doctor unfreeze /s/nova.md` when the repair is done
  - 2 facts were never said in the turns they cite: `clanka doctor check-facts /s/nova.md`
  - a conversation has been open since 4 days ago: sleep on it, or `clanka doctor end-session /s/nova.md`
  + slept on 2 nights
  - sleeping on the nights left failed: offline
  - 2 nights ended but were never slept on, and config.toml has no [model] to sleep with
  - 2 nights ended but were never slept on: `--sleep` sleeps on them (model calls)
  + wrote 5 queued lore lines to their ledgers
  - 5 lore lines wait to be written: read-only
  - 5 lore lines wait to be written to their ledgers: `--apply` writes them
  · 1.5 MB of memory
  - 2.0 MB of the database is free space: `--apply` gives it back
  + compacted the database from 3.0 MB to 1.0 MB
Lore  /lore
  - lore lint: bad id
  + struck 2 lines that repeat their writer's own
  - harbor: Ada's [0a1b2c3d] repeats their own [4e5f6a7b]: `clanka lore strike harbor 0a1b2c3d`
  - lighthouse: a companion started it and nobody wrote it: `clanka lore new lighthouse`
  - harbor: 41 lines since its last digest: `clanka lore redigest <soul> harbor`
  · harbor: 1 lines by Zed, who is not on this machine
";
        let printed = text(&report);
        for (got, want) in printed.lines().zip(expected.lines()) {
            assert_eq!(got, want);
        }
        assert_eq!(printed, expected);
        assert_eq!(summary(&report), "30 things left for you.");
        let none = TidyReport {
            sections: Vec::new(),
            left: 0,
            stopped: false,
        };
        assert_eq!(summary(&none), "Nothing left to do.");
    }
}
