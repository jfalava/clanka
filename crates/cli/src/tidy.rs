//! `clanka tidy`: the routine chores over every companion and the lore. It
//! reports by default; `--apply` does what needs no model and no decision,
//! `--sleep` the nights left unslept and `--strike-repeats` strikes lines.
//! Anything that needs a decision is only reported, with the command to run.

use crate::doctor::now;
use crate::lore::missing_grants;
use crate::soul::LintReport;
use anyhow::Result;
use clanka::setup::{self, Config, Paths, SharedEmbedder};
use clanka::status;
use clanka_core::lore::{KEEPER_AFTER, Kind, Line};
use clanka_core::soul::Soul;
use clanka_core::{Companion, Lore, PersonaStatus};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A conversation open longer than this is reported.
const STALE_DAYS: i64 = 3;

/// Free pages and write-ahead log worth compacting, in bytes.
const COMPACT_AT: u64 = 1024 * 1024;

pub struct Asked {
    pub soul: Option<PathBuf>,
    pub apply: bool,
    pub sleep: bool,
    pub strike_repeats: bool,
}

/// What a pass found: `left` is what still needs you; `notes` need nothing.
#[derive(Default)]
struct Found {
    left: usize,
}

impl Found {
    /// Something that still needs attention.
    fn todo(&mut self, line: &str) {
        self.left += 1;
        println!("  - {line}");
    }

    fn done(line: &str) {
        println!("  + {line}");
    }

    fn note(line: &str) {
        println!("  · {line}");
    }
}

/// False when something is left for you to do.
pub fn run(paths: &Paths, asked: &Asked) -> Result<bool> {
    let config = Config::load(paths)?;
    let souls = match &asked.soul {
        Some(soul) => vec![soul.clone()],
        None => paths.soul_files()?,
    };
    let embedder = SharedEmbedder::load(paths)?;
    let mut found = Found::default();
    let mut known = Vec::new();
    for soul in &paths.soul_files()? {
        if let Ok(s) = Soul::load(soul) {
            known.push(s.traits.id.to_string());
        }
    }
    let lore = config.lore(paths);
    let ids = lore.ids()?;
    for path in &souls {
        companion(paths, &config, &embedder, path, &ids, asked, &mut found)?;
    }
    if asked.soul.is_none() {
        lore_pass(&lore, &known, asked, &mut found)?;
    }
    if found.left == 0 {
        clanka::ui::success("Nothing left to do.");
    } else {
        println!("{} things left for you.", found.left);
    }
    Ok(found.left == 0)
}

fn companion(
    paths: &Paths,
    config: &Config,
    embedder: &SharedEmbedder,
    path: &Path,
    ids: &[String],
    asked: &Asked,
    found: &mut Found,
) -> Result<()> {
    let soul = match Soul::load(path) {
        Ok(soul) => soul,
        Err(e) => {
            println!("{}", path.display());
            found.todo(&format!("does not load: {e}"));
            return Ok(());
        }
    };
    println!("{}  {}", soul.traits.name, path.display());
    let shown = path.display();
    for warning in LintReport::of(&soul).warnings {
        found.todo(&format!("soul lint: {warning}"));
    }
    for warning in missing_grants(&soul, ids) {
        Found::note(&warning);
    }
    if !paths.data.join(format!("{}.db", soul.traits.id)).exists() {
        Found::note("never opened");
        return Ok(());
    }
    status::phase(&format!("Looking over {}", soul.traits.name));
    let model = if asked.sleep {
        config.model_of(path)?
    } else {
        None
    };
    let mut c = match setup::open(paths, path, embedder.clone(), model.as_ref()) {
        Ok(c) => c,
        Err(e) if code(&e) == Some("embedder_changed") => {
            if !asked.apply {
                found.todo(&format!(
                    "its vectors are from another embedding model: `--apply` rebuilds them \
                     (or `clanka doctor reembed {shown}`)"
                ));
                return Ok(());
            }
            status::phase(&format!("Rebuilding the vectors of {}", soul.traits.name));
            match setup::reembed(paths, path, embedder.clone(), &mut status::progress) {
                Ok(_) => Found::done(
                    "rebuilt its vectors with the embedding model config.toml names; restart \
                     anything that has it open, such as the Hermes gateway",
                ),
                Err(e) => found.todo(&skipped("rebuilding its vectors", &e)),
            }
            status::quiet();
            setup::open(paths, path, embedder.clone(), model.as_ref())?
        }
        Err(e) if code(&e) == Some("sqlite_busy") => {
            found.todo(&skipped("opening it", &e));
            return Ok(());
        }
        Err(e) => {
            found.todo(&format!("does not open: {e:#}"));
            return Ok(());
        }
    };
    status::quiet();
    memory(&mut c, &shown.to_string(), asked, model.is_some(), found)?;
    Ok(())
}

fn memory(
    c: &mut Companion,
    shown: &str,
    asked: &Asked,
    can_sleep: bool,
    found: &mut Found,
) -> Result<()> {
    if let PersonaStatus::Changed { .. } = c.persona_status() {
        found.todo(&format!(
            "its persona changed since its memories were written: `clanka soul continue`, \
             `update` or `fork` {shown}"
        ));
    }
    if c.is_frozen()? {
        found.todo(&format!(
            "frozen by the doctor: `clanka doctor unfreeze {shown}` when the repair is done"
        ));
    }
    let facts = c.check_facts()?.len();
    if facts > 0 {
        found.todo(&format!(
            "{facts} facts were never said in the turns they cite: `clanka doctor check-facts \
             {shown}`"
        ));
    }
    if let Some(session) = c.session_in_progress()?
        && let Some(at) = c.last_turn_at(session)?
    {
        let days = (now() - at) / (24 * 60 * 60 * 1000);
        if days >= STALE_DAYS {
            found.todo(&format!(
                "a conversation has been open since {days} days ago: sleep on it, or \
                 `clanka doctor end-session {shown}`"
            ));
        }
    }
    let nights = c.unconsolidated()?.len();
    if nights > 0 {
        if asked.sleep && can_sleep {
            status::phase("Sleeping on what ended");
            status::session().count_model_calls();
            match c.consolidate() {
                Ok(done) => Found::done(&format!("slept on {} nights", done.len())),
                Err(e) => found.todo(&format!("sleeping on the nights left failed: {e}")),
            }
            status::quiet();
        } else if asked.sleep {
            found.todo(&format!(
                "{nights} nights ended but were never slept on, and config.toml has no [model] \
                 to sleep with"
            ));
        } else {
            found.todo(&format!(
                "{nights} nights ended but were never slept on: `--sleep` sleeps on them (model \
                 calls)"
            ));
        }
    }
    let queued = c.queued_lore()?;
    if queued > 0 {
        if asked.apply && !c.is_frozen()? {
            match c.flush_lore() {
                Ok(n) => Found::done(&format!("wrote {n} queued lore lines to their ledgers")),
                Err(e) => found.todo(&format!("{queued} lore lines wait to be written: {e}")),
            }
        } else {
            found.todo(&format!(
                "{queued} lore lines wait to be written to their ledgers: `--apply` writes them"
            ));
        }
    }
    // Free pages only: the last handle to close folds the log back in anyway.
    let storage = c.storage()?;
    let spare = storage.free;
    let mb = |b: u64| b as f64 / 1_048_576.0;
    if spare < COMPACT_AT {
        Found::note(&format!("{:.1} MB of memory", mb(storage.file)));
    } else if asked.apply {
        status::phase("Compacting the database");
        match c.compact() {
            Ok(after) => Found::done(&format!(
                "compacted the database from {:.1} MB to {:.1} MB",
                mb(storage.file + storage.wal),
                mb(after.file + after.wal)
            )),
            Err(e) => found.todo(&skipped("compacting the database", &e.into())),
        }
        status::quiet();
    } else {
        found.todo(&format!(
            "{:.1} MB of the database is free space: `--apply` gives it back",
            mb(spare)
        ));
    }
    Ok(())
}

fn lore_pass(lore: &Lore, known: &[String], asked: &Asked, found: &mut Found) -> Result<()> {
    println!("Lore  {}", lore.dir.display());
    for problem in lore.problems()? {
        found.todo(&format!("lore lint: {}", problem.text));
    }
    let repeated = lore.repeated_lines()?;
    if asked.strike_repeats && !repeated.is_empty() {
        let mut by_entry: BTreeMap<&str, Vec<Line>> = BTreeMap::new();
        for r in &repeated {
            let mut strike = Line::new(Kind::Strike, "user", "", now());
            strike.line = Some(r.line.id);
            by_entry.entry(&r.entry).or_default().push(strike);
        }
        for (entry, strikes) in by_entry {
            lore.append(entry, &strikes, None)?;
        }
        Found::done(&format!(
            "struck {} lines that repeat their writer's own",
            repeated.len()
        ));
    } else {
        for r in &repeated {
            found.todo(&format!(
                "{}: {}'s [{}] repeats their own [{}]: `clanka lore strike {} {}`",
                r.entry,
                r.line.name,
                r.line.short(),
                r.earlier.short(),
                r.entry,
                r.line.short()
            ));
        }
    }
    for id in lore.ids()? {
        let Ok(Some(entry)) = lore.entry(&id) else {
            continue;
        };
        if entry.stub {
            found.todo(&format!(
                "{id}: a companion started it and nobody wrote it: `clanka lore new {id}`"
            ));
        }
        if !entry.front.sealed && entry.unfolded() > KEEPER_AFTER {
            found.todo(&format!(
                "{id}: {} lines since its last digest: `clanka lore redigest <soul> {id}`",
                entry.unfolded()
            ));
        }
        let mut strangers: BTreeMap<&str, usize> = BTreeMap::new();
        for line in entry.view().lines {
            if line.by != "user" && !known.contains(&line.by) {
                *strangers.entry(&line.name).or_default() += 1;
            }
        }
        for (name, n) in strangers {
            Found::note(&format!(
                "{id}: {n} lines by {name}, who is not on this machine"
            ));
        }
    }
    Ok(())
}

fn code(error: &anyhow::Error) -> Option<&'static str> {
    error
        .downcast_ref::<clanka_core::Error>()
        .map(clanka_core::Error::code)
}

/// A chore left undone, saying so plainly when another process held the
/// database.
fn skipped(what: &str, error: &anyhow::Error) -> String {
    if code(error) == Some("sqlite_busy") {
        format!(
            "skipped {what}: another process is writing to it, such as the Hermes gateway; run \
             tidy again when it is idle"
        )
    } else {
        format!("{what} failed: {error:#}")
    }
}
