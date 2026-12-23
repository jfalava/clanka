//! What clanka does for a person, one function per action, each returning the
//! data the action produced as `clanka-protocol` declares it. The commands
//! print it and `clanka rpc` sends it as JSON, so the two never differ.
//!
//! The core's own types reach the protocol's through JSON ([`wire`]), and the
//! protocol's refuse a field they don't know, so a change to one that the
//! other lacks fails the first test that runs the action.

use anyhow::{Context, Result};
use clanka::setup::{self, Config, Keys, Paths};
use clanka_core::deps::LlmRequest;
use clanka_core::lore::{Kind, Line, Note, parse_entry, valid_id};
use clanka_core::model::{Section, SessionEnd};
use clanka_core::soul::Soul;
use clanka_core::{Companion, Lore, PersonaStatus};
use clanka_protocol::RpcError;
use clanka_protocol::model::{
    Anchored, Check, Created, Deletion, Detail, Drafted, Ended, EvalCase, EvalReport, EvalText,
    ExportRemoved, Exported, FactIssue, FileText, Forked, Found, GatewayRestarted, Imported, Lint,
    Listed, LoreCreated, LoreEntry, LoreIndex, LoreLine, LoreLint, LoreListed, LoreNote,
    LoreWritten, Memory, ModelFetched, ModelState, Mood, Overview, Redigested, Reembedded,
    ReplyTics, Reread, RestorePlan, Restored, Rollback, RollbackPlan, SectionHistory, Session,
    Settled, Snapshot, SoulWritten, Struck, StruckBy, Tic, TicKind, TidyReport, Updated,
    WriteEntry,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::path::Path;
use uuid::Uuid;

/// A core value as the protocol declares it.
pub fn wire<T: Serialize, U: DeserializeOwned>(value: &T) -> Result<U> {
    Ok(serde_json::from_value(serde_json::to_value(value)?)?)
}

/// A refusal the CLI prints and `clanka rpc` answers with its own code.
pub fn refused(message: impl Into<String>) -> anyhow::Error {
    RpcError::new(RpcError::REFUSED, message).into()
}

/// The file an edit started from changed since.
fn stale(what: &str) -> anyhow::Error {
    RpcError::new(
        RpcError::STALE,
        format!("{what} changed since this edit started; your edit is kept, but read the file again before saving it"),
    )
    .into()
}

/// `clanka list`: every soul.md here, without opening a database.
pub fn list(paths: &Paths) -> Result<Vec<Listed>> {
    let souls = paths.soul_files()?;
    Ok(souls.iter().map(|path| listed(paths, path)).collect())
}

/// One soul.md as `clanka list` shows it.
pub fn listed(paths: &Paths, path: &Path) -> Listed {
    let soul = path.display().to_string();
    match Soul::load(path) {
        Ok(loaded) => Listed {
            soul,
            id: Some(loaded.traits.id),
            name: Some(loaded.traits.name),
            db_bytes: std::fs::metadata(paths.data.join(format!("{}.db", loaded.traits.id)))
                .ok()
                .map(|meta| meta.len()),
            error: None,
        },
        Err(e) => Listed {
            soul,
            id: None,
            name: None,
            db_bytes: None,
            error: Some(e.to_string()),
        },
    }
}

/// A companion's state, mood, note and soul sections; `model` is the one that
/// re-reads its memories, if config.toml has one for it.
pub fn overview(c: &Companion, model: Option<String>) -> Result<Overview> {
    let session = if c.dreaming()?.is_some() {
        Session::Dream
    } else if c.session_in_progress()?.is_some() {
        Session::Conversation
    } else {
        Session::None
    };
    let mut sections = Vec::new();
    for name in [Section::AboutUser, Section::Relationship] {
        sections.push(SectionHistory {
            name: wire(&name)?,
            versions: wire(&c.section_history(name)?)?,
        });
    }
    let traits = &c.soul().traits;
    Ok(Overview {
        id: traits.id,
        name: traits.name.clone(),
        soul: c.soul_path().display().to_string(),
        frozen: c.is_frozen()?,
        ooc: c.out_of_character()?.is_some(),
        archived: c.is_archived()?,
        persona_changed: matches!(c.persona_status(), PersonaStatus::Changed { .. }),
        session,
        nights_waiting: c.unconsolidated()?.len(),
        mood: c.mood()?.as_ref().map(wire::<_, Mood>).transpose()?,
        note: c.last_turn_note()?.map(|(_, note)| note),
        sections,
        model,
    })
}

/// `clanka memories`: every memory, replaced ones included, oldest first.
pub fn memories(c: &Companion) -> Result<Vec<Memory>> {
    wire(&c.memories()?)
}

/// One memory's history and the turns it was written from.
pub fn detail(c: &Companion, memory: i64) -> Result<Detail> {
    // Says so when there is no such memory, instead of two empty lists.
    c.memory(memory)?;
    Ok(Detail {
        versions: wire(&c.memory_versions(memory)?)?,
        turns: wire(&c.source_turns(memory)?)?,
    })
}

/// `clanka recall`: what a query brings up. `search`, not `recall`: nothing is
/// marked as recalled.
pub fn recall(c: &Companion, query: &str) -> Result<Found> {
    let ranking = c.ranking();
    Ok(Found {
        found: wire(&c.search(query, ranking)?)?,
        limit: ranking.limit,
        min_relevance: ranking.min_relevance,
        min_score: ranking.min_score,
    })
}

/// `clanka doctor log`: every write at or after `since`, oldest first.
pub fn log(c: &Companion, since: Option<i64>) -> Result<Vec<WriteEntry>> {
    // `writes_since` is exclusive.
    wire(&c.writes_since(since.map_or(i64::MIN, |at| at - 1))?)
}

/// `clanka doctor check-facts`.
pub fn check_facts(c: &Companion) -> Result<Vec<FactIssue>> {
    wire(&c.check_facts()?)
}

/// `clanka doctor freeze` and `unfreeze`.
pub fn freeze(c: &mut Companion, frozen: bool) -> Result<()> {
    Ok(c.set_frozen(frozen)?)
}

/// `clanka doctor end-session`: an open dream is dropped, else the open
/// conversation ends without a night.
pub fn end_session(c: &mut Companion) -> Result<Ended> {
    if c.drop_dream()?.is_some() {
        return Ok(Ended {
            ended: Session::Dream,
        });
    }
    let ended = match c.session_in_progress()? {
        Some(session) => {
            c.end_session(session, SessionEnd::Doctor)?;
            Session::Conversation
        }
        None => Session::None,
    };
    Ok(Ended { ended })
}

/// What deleting these memories would remove besides them; changes nothing.
pub fn delete_plan(c: &Companion, ids: &[i64]) -> Result<Deletion> {
    wire(&c.delete_plan(ids)?)
}

/// `clanka doctor delete`: all of them, or none when one is not there.
pub fn delete(c: &mut Companion, ids: &[i64]) -> Result<Deletion> {
    c.delete_plan(ids)?;
    wire(&c.delete_memories(ids)?)
}

/// What rolling back to `to` would undo, and the write-log head it was worked
/// out against.
pub fn rollback_plan(c: &Companion, to: i64) -> Result<RollbackPlan> {
    // `rollback_to` is exclusive.
    Ok(RollbackPlan {
        plan: wire(&c.rollback_plan(to - 1)?)?,
        seen: c.write_log_head()?,
    })
}

/// `clanka doctor rollback`: undoes every write at or after `to`. With `seen`,
/// refuses when the memory was written to after the plan that was shown.
pub fn rollback(c: &mut Companion, to: i64, seen: Option<i64>) -> Result<Rollback> {
    if seen.is_some_and(|seen| c.write_log_head().is_ok_and(|head| head != seen)) {
        return Err(refused(
            "The memory was written to after this rollback was worked out. Look at what it \
             would do now.",
        ));
    }
    wire(&c.rollback_to(to - 1)?)
}

/// `clanka doctor reinterpret`, on a companion opened on its model.
pub fn reinterpret(c: &mut Companion, ids: &[i64]) -> Result<Reread> {
    let reflection = c.reinterpret(ids)?;
    Ok(Reread {
        rewritten: reflection
            .calls
            .iter()
            .filter(|call| call.ok && call.name == "reinterpret")
            .count(),
        model_calls: reflection.rounds,
        refused: reflection
            .calls
            .iter()
            .filter(|call| !call.ok)
            .map(|call| format!("{}: {}", call.name, call.result))
            .collect(),
    })
}

/// `clanka soul lint`: the soul's report, with the lore grants that name no
/// entry here as warnings, since the entry may be on another machine.
pub fn soul_lint(paths: &Paths, soul: &Soul) -> Lint {
    let mut report = clanka::lint::lint(soul);
    if let Ok(ids) = Config::load(paths).and_then(|c| Ok(c.lore(paths).ids()?)) {
        report
            .warnings
            .extend(crate::lore::missing_grants(soul, &ids));
    }
    report
}

/// Refuses a persona choice on an archived companion: only a fork finishes it.
fn refuse_archived(c: &Companion) -> Result<()> {
    if c.is_archived()? {
        return Err(refused(format!(
            "{} points at an archived companion; fork it again to finish forking it",
            c.soul_path().display()
        )));
    }
    Ok(())
}

/// `clanka soul continue`: accepts the edited persona and keeps every memory
/// as it was felt. Changes nothing when the persona did not change.
pub fn persona_continue(c: &mut Companion) -> Result<Settled> {
    refuse_archived(c)?;
    if !matches!(c.persona_status(), PersonaStatus::Changed { .. }) {
        return Ok(Settled { changed: false });
    }
    c.continue_with_persona()?;
    Ok(Settled { changed: true })
}

/// `clanka soul update`, on a companion opened on its model. `progress` hears
/// how many memories are re-read, of how many, before the first batch and
/// after each. A failed update has already accepted the persona and left it
/// frozen, the one way to need an update with the persona unchanged.
pub fn persona_update(
    c: &mut Companion,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<Updated> {
    refuse_archived(c)?;
    if !matches!(c.persona_status(), PersonaStatus::Changed { .. }) && !c.is_frozen()? {
        return Ok(Updated {
            changed: false,
            rewritten: 0,
            model_calls: 0,
            frozen: false,
        });
    }
    let reflections = c.update_persona(progress)?;
    Ok(Updated {
        changed: true,
        rewritten: reflections
            .iter()
            .flat_map(|r| &r.calls)
            .filter(|call| call.ok && call.name == "reinterpret")
            .count(),
        model_calls: reflections.iter().map(|r| r.rounds).sum(),
        frozen: c.is_frozen()?,
    })
}

/// `clanka soul fork`: archives the companion, then moves its soul.md to a new
/// ID and key. The key is stored first and the file replaced last, so stopping
/// anywhere leaves either the old companion or an archived one that another
/// fork finishes.
pub fn fork(paths: &Paths, c: &mut Companion) -> Result<Forked> {
    let soul = c.soul_path().to_owned();
    let text =
        std::fs::read_to_string(&soul).with_context(|| format!("reading {}", soul.display()))?;
    let old = Soul::parse(&text)?.traits.id;
    let new = uuid::Uuid::now_v7();
    let forked = crate::soul::with_id(&text, old, new)?;
    Keys::new(paths, &Config::load(paths)?).store(new, &setup::random_hex(32))?;
    c.archive()?;
    replace(&soul, &forked)?;
    Ok(Forked {
        archived: old,
        id: new,
    })
}

/// Replaces a file whole: a `.part` beside it with the same permissions,
/// renamed over it, so a reader never sees half of it.
pub fn replace(path: &Path, text: &str) -> Result<()> {
    // A symlinked soul.md stays a link to the file it names.
    let path = &dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let partial = path.with_extension("md.part");
    std::fs::write(&partial, text).with_context(|| format!("writing {}", partial.display()))?;
    if let Ok(meta) = std::fs::metadata(path) {
        std::fs::set_permissions(&partial, meta.permissions())?;
    }
    std::fs::rename(&partial, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// The SHA-256 of a text, as lowercase hex: what an edit sends back to say
/// which file it started from.
pub fn hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A file to edit, a soul.md or a lore entry: its whole text and its hash.
pub fn file_text(path: &Path) -> Result<FileText> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(FileText {
        path: path.display().to_string(),
        hash: hash(&text),
        text,
    })
}

/// Replaces the soul.md of companion `id` with an edit of it. Refused when the
/// text is no soul.md, names another companion, or the file is no longer the
/// one the edit started from (`base`), so the edit can be kept and nothing is
/// broken or overwritten.
pub fn soul_write(
    paths: &Paths,
    soul: &Path,
    id: uuid::Uuid,
    text: &str,
    base: &str,
) -> Result<SoulWritten> {
    let parsed = Soul::parse(text).map_err(|e| refused(format!("not a valid soul.md: {e}")))?;
    if parsed.traits.id != id {
        return Err(refused(format!(
            "the edit's id is {}, not this companion's {id}; fork it to start another",
            parsed.traits.id
        )));
    }
    let now =
        std::fs::read_to_string(soul).with_context(|| format!("reading {}", soul.display()))?;
    if hash(&now) != base {
        return Err(stale("the soul.md"));
    }
    replace(soul, text)?;
    Ok(SoulWritten {
        hash: hash(text),
        lint: soul_lint(paths, &parsed),
    })
}

/// Where a draft is.
pub enum Round {
    /// The model is writing round `round` of at most `of`.
    Writing { round: usize, of: usize },
    /// Round `round` came back with this many words and warnings.
    Written {
        round: usize,
        words: usize,
        warnings: usize,
    },
}

/// `clanka soul draft`: the configured model, or the `writer` command, writes
/// a body from the brief (see [`draft_body`]), and the result becomes a
/// companion.
pub fn draft(
    paths: &Paths,
    name: &str,
    brief: &str,
    rounds: usize,
    writer: Option<&str>,
    model: &mut dyn FnMut() -> Result<()>,
    progress: &mut dyn FnMut(Round) -> Result<()>,
) -> Result<Drafted> {
    use clanka_core::deps::Llm;
    let llm = match writer {
        Some(_) => None,
        None => match Config::load(paths)?.model {
            Some(model) => Some(clanka::llm::OpenAiModel::new(model)),
            None => {
                return Err(refused(format!(
                    "no model configured to write the soul; add a [model] section to {}, pass \
                     --writer with a command that runs one, or write the body with any model \
                     from `clanka soul guide` and pass it to `clanka init --from`",
                    paths.config_file().display()
                )));
            }
        },
    };
    let mut write = |request: &LlmRequest| match (writer, &llm) {
        (Some(command), _) => crate::soul::write_through(command, request),
        (None, Some(llm)) => Ok(llm.complete(request)?.text),
        (None, None) => unreachable!("a writer or a model was chosen above"),
    };
    // Before the first round: a paid draft is never lost to a failed download.
    model()?;
    let (body, lint, used) = draft_body(&mut write, name, brief, rounds, progress)?;
    let (id, text) = crate::soul::new_soul(name, &body)?;
    let soul = crate::soul::create(paths, id, &text)?;
    Ok(Drafted {
        soul: soul.display().to_string(),
        id,
        rounds: used,
        lint,
    })
}

/// The draft's rounds: `write` answers a request with a body, which hears the
/// lint's warnings back up to `rounds` times. `progress` hears each round, and
/// an error from it stops the draft. Answers the body, its lint and how many
/// rounds it took.
pub fn draft_body(
    write: &mut dyn FnMut(&LlmRequest) -> Result<String>,
    name: &str,
    brief: &str,
    rounds: usize,
    progress: &mut dyn FnMut(Round) -> Result<()>,
) -> Result<(String, Lint, usize)> {
    use clanka_core::deps::LlmMessage;
    let mut request = LlmRequest {
        system: format!(
            "{}\n\nYou are writing the soul.md body for a new companion named {name}. Reply with \
             the Markdown body only: it starts with the line `# {name}`, has no frontmatter and \
             no code fence, and follows the guide above.",
            crate::soul::guide()
        ),
        messages: vec![LlmMessage::user(format!("The brief: {brief}"))],
        tools: Vec::new(),
        temperature: 0.8,
    };
    // A `rounds` of usize::MAX from a request must not overflow.
    let last = rounds.saturating_add(1);
    for round in 1..=last {
        progress(Round::Writing { round, of: last })?;
        let body = crate::soul::unfenced(&write(&request)?);
        let lint = crate::soul::lint_draft(name, &body);
        progress(Round::Written {
            round,
            words: body.split_whitespace().count(),
            warnings: lint.warnings.len(),
        })?;
        if lint.warnings.is_empty() || round == last {
            return Ok((body, lint, round));
        }
        request.messages.push(LlmMessage::assistant(body));
        request.messages.push(LlmMessage::user(format!(
            "`clanka soul lint` says:\n- {}\n\nReply with the whole corrected body.",
            lint.warnings.join("\n- ")
        )));
    }
    unreachable!("the last round returns")
}

/// A ledger line as the protocol sends it.
fn lore_line(line: &Line) -> Result<LoreLine> {
    Ok(LoreLine {
        id: line.id,
        short: line.short(),
        kind: wire(&line.kind)?,
        by: line.by.clone(),
        name: line.name.clone(),
        provenance: line.provenance.as_ref().map(wire).transpose()?,
        at: line.at,
        text: line.text.clone(),
    })
}

/// `clanka lore list`: every entry, or why it can't be read, and the files
/// whose name is no entry ID.
pub fn lore_list(lore: &Lore) -> Result<LoreIndex> {
    let mut entries = Vec::new();
    for id in lore.ids()? {
        let listed = match lore.entry(&id) {
            Ok(Some(entry)) => LoreListed {
                title: Some(entry.front.title.clone()),
                standing: entry.unfolded(),
                stub: entry.stub,
                sealed: entry.front.sealed,
                error: None,
                id,
            },
            Ok(None) => continue,
            Err(e) => LoreListed {
                id,
                title: None,
                standing: 0,
                stub: false,
                sealed: false,
                error: Some(e.to_string()),
            },
        };
        entries.push(listed);
    }
    let unread = lore
        .files()?
        .into_iter()
        .filter(|path| !lore.id_of(path).is_some_and(|id| valid_id(&id)))
        .map(|path| path.display().to_string())
        .collect();
    Ok(LoreIndex {
        dir: lore.dir.display().to_string(),
        entries,
        unread,
    })
}

/// `clanka lore show`: an entry, what stands in its ledger, and its file to edit.
pub fn lore_show(lore: &Lore, id: &str) -> Result<LoreEntry> {
    let Some(entry) = lore.entry(id)? else {
        return Err(RpcError::new(
            RpcError::NOT_FOUND,
            format!("there is no entry {id:?} in {}", lore.dir.display()),
        )
        .into());
    };
    let view = entry.view();
    let file = match entry.stub {
        true => FileText {
            path: lore.entry_path(id).display().to_string(),
            text: new_entry_text(&entry.front.title),
            hash: hash(""),
        },
        false => file_text(&lore.entry_path(id))?,
    };
    Ok(LoreEntry {
        id: entry.id.clone(),
        title: entry.front.title.clone(),
        text: entry.text.clone(),
        stub: entry.stub,
        sealed: entry.front.sealed,
        digest: view.digest.map(lore_line).transpose()?,
        anchored: view
            .anchored
            .iter()
            .map(|(deed, quote)| {
                Ok(Anchored {
                    line: lore_line(deed)?,
                    quote: (*quote).to_owned(),
                })
            })
            .collect::<Result<_>>()?,
        lines: view
            .lines
            .iter()
            .map(|l| lore_line(l))
            .collect::<Result<_>>()?,
        struck: entry
            .lines
            .iter()
            .filter(|l| l.kind == Kind::Strike)
            .count(),
        unreadable: entry.bad_lines,
        file,
    })
}

fn entry_id(id: &str) -> Result<()> {
    if !valid_id(id) {
        return Err(refused(format!(
            "{id:?} is not an entry ID: segments of a-z, 0-9 and -, separated by /"
        )));
    }
    Ok(())
}

/// What `lore new` writes: the frontmatter, to fill in.
fn new_entry_text(title: &str) -> String {
    let title = toml::Value::String(title.to_owned()).to_string();
    format!("+++\ntitle = {title}\naliases = []\n+++\n\n")
}

/// `clanka lore new`: an entry's file with its frontmatter, to fill in. Makes
/// the directory a git repository when git is installed and it isn't one.
pub fn lore_new(lore: &Lore, id: &str, title: Option<String>) -> Result<LoreCreated> {
    entry_id(id)?;
    let path = lore.entry_path(id);
    if path.exists() {
        return Err(refused(format!("{} exists already", path.display())));
    }
    // A stub a companion made keeps its title.
    let title = match title {
        Some(title) => title,
        None => match lore.entry(id)? {
            Some(stub) => stub.front.title,
            None => id.rsplit('/').next().unwrap_or(id).replace('-', " "),
        },
    };
    std::fs::create_dir_all(&lore.dir)?;
    let git = lore.git_init();
    lore.write_entry(id, &new_entry_text(&title))?;
    Ok(LoreCreated {
        path: path.display().to_string(),
        git,
    })
}

/// `clanka lore set`: replaces an entry's whole file. Refused when the text
/// does not parse, or, with `base`, when the file is no longer the one the
/// edit started from.
pub fn lore_set(lore: &Lore, id: &str, text: &str, base: Option<&str>) -> Result<LoreWritten> {
    entry_id(id)?;
    parse_entry(text).map_err(|e| refused(format!("{e}; the entry is unchanged")))?;
    if let Some(base) = base {
        let now = std::fs::read_to_string(lore.entry_path(id)).unwrap_or_default();
        if hash(&now) != base {
            return Err(stale("the entry"));
        }
    }
    lore.write_entry(id, text)?;
    Ok(LoreWritten { hash: hash(text) })
}

/// `clanka lore lint`: every problem in the lore and the souls' grants.
pub fn lore_lint(paths: &Paths, lore: &Lore) -> Result<LoreLint> {
    let mut errors: Vec<String> = lore.problems()?.into_iter().map(|p| p.text).collect();
    let mut warnings = Vec::new();
    let ids = lore.ids()?;
    for id in &ids {
        if let Ok(Some(entry)) = lore.entry(id) {
            for open in entry.front.opens.iter().filter(|o| !ids.contains(o)) {
                warnings.push(format!("{id}: opens {open:?}, which is no entry"));
            }
        }
    }
    for soul in paths.soul_files()? {
        match Soul::load(&soul) {
            Ok(s) => warnings.extend(
                crate::lore::missing_grants(&s, &ids)
                    .into_iter()
                    .map(|w| format!("{}: {w}", soul.display())),
            ),
            Err(e) => errors.push(format!("{}: {e}", soul.display())),
        }
    }
    if !lore.dir.exists() {
        warnings.push(format!("{} does not exist yet", lore.dir.display()));
    } else if !lore.has_git() {
        warnings.push(format!(
            "{} is not a git repository, or git is not installed: changes to the lore are not \
             kept on record",
            lore.dir.display()
        ));
    }
    Ok(LoreLint {
        errors,
        warnings,
        entries: ids.len(),
    })
}

/// `clanka lore strike <id> <line>`: hides a companion's line from every reader.
pub fn lore_strike(lore: &Lore, id: &str, reference: &str, now: i64) -> Result<Struck> {
    Ok(Struck {
        line: lore_line(&lore.strike(id, reference, now)?)?,
    })
}

/// `clanka lore strike --by --since`: every line `soul`'s companion added at
/// or after `from`, in every entry. A `dry_run` counts them and strikes none.
pub fn lore_strike_by(
    lore: &Lore,
    soul: &Soul,
    from: i64,
    now: i64,
    dry_run: bool,
) -> Result<StruckBy> {
    let me = soul.traits.id.to_string();
    let mut struck = 0;
    for id in lore.ids()? {
        let Some(entry) = lore.entry(&id)? else {
            continue;
        };
        let view = entry.view();
        let strikes: Vec<Line> = view
            .lines
            .iter()
            .copied()
            .chain(view.digest)
            .filter(|l| l.by == me && l.at >= from)
            .map(|l| {
                let mut strike = Line::new(Kind::Strike, "user", "", now);
                strike.line = Some(l.id);
                strike
            })
            .collect();
        if !dry_run {
            lore.append(&id, &strikes, None)?;
        }
        struck += strikes.len();
    }
    Ok(StruckBy { struck })
}

fn lore_note(note: Note) -> Result<LoreNote> {
    Ok(LoreNote {
        id: note.id,
        entry: note.entry,
        text: note.text,
        provenance: wire(&note.provenance)?,
        released: note.released,
        created_at: note.created_at,
    })
}

/// `clanka lore notes`: a companion's notes on the lore, newest first.
pub fn lore_notes(c: &Companion, entry: Option<&str>) -> Result<Vec<LoreNote>> {
    c.lore_notes(entry)?.into_iter().map(lore_note).collect()
}

/// `clanka lore forget`: deletes one of a companion's notes.
pub fn lore_forget(c: &mut Companion, note: i64) -> Result<LoreNote> {
    lore_note(c.forget_lore_note(note)?)
}

/// `clanka lore redigest`, on a companion opened on its model.
pub fn lore_redigest(c: &mut Companion, id: &str) -> Result<Redigested> {
    Ok(Redigested {
        digest: c.redigest(id)?,
    })
}

/// Fetches one file of a model: `url` to `path`, kept only when its SHA-256
/// is `sha256`. Its progress hears the bytes read of the size (0 when the
/// server does not say) and stops it by answering false. [`fetch`] is the
/// real one; tests pass their own.
pub type Fetch =
    dyn Fn(&str, &Path, &str, &mut dyn FnMut(usize, usize) -> bool) -> Result<()> + Send + Sync;

/// `clanka embedding` at rest: the model config.toml names and which of its
/// files are not here. Only whether each exists is checked: a damaged one
/// shows as here until a download checks it.
pub fn embedding_state(paths: &Paths) -> Result<ModelState> {
    let embedding = Config::load(paths)?.embedding.model;
    let dir = embedding.dir(paths);
    Ok(ModelState {
        setting: embedding.setting().into(),
        model: embedding.id().into(),
        dir: dir.display().to_string(),
        missing: embedding
            .files()
            .iter()
            .filter(|(local, ..)| !dir.join(local).exists())
            .map(|(local, ..)| (*local).to_owned())
            .collect(),
    })
}

/// `clanka embedding`: fetches each file of the model config.toml names that
/// is missing or not the expected one (a download cut off by hand, a damaged
/// disk). `progress` hears each file's bytes and stops the download by
/// answering false; the files already whole stay.
pub fn embedding_download(
    paths: &Paths,
    fetch: &Fetch,
    progress: &mut dyn FnMut(&str, usize, usize) -> bool,
) -> Result<ModelFetched> {
    let embedding = Config::load(paths)?.embedding.model;
    let dir = embedding.dir(paths);
    std::fs::create_dir_all(&dir)?;
    let mut fetched = Vec::new();
    for (local, remote, sha256) in embedding.files() {
        let path = dir.join(local);
        if path.exists() && setup::sha256_file(&path)? == sha256 {
            continue;
        }
        let url = format!("{}/{remote}", embedding.repo());
        fetch(&url, &path, sha256, &mut |done, total| {
            progress(local, done, total)
        })?;
        fetched.push(local.to_owned());
    }
    Ok(ModelFetched {
        model: embedding.id().into(),
        dir: dir.display().to_string(),
        fetched,
    })
}

/// The real [`Fetch`]: downloads `url` over HTTPS.
pub fn fetch(
    url: &str,
    path: &Path,
    sha256: &str,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<()> {
    use std::io::{Read, Write};
    let mut response = ureq::get(url).call().with_context(|| url.to_owned())?;
    // 0 when the server doesn't say: then there is no percentage.
    let size = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024 * 1024)
        .reader();
    // Written whole, checked and renamed, so a download that was
    // interrupted or answered with something else never looks complete.
    let partial = path.with_extension("part");
    let mut file = std::fs::File::create(&partial)?;
    let (mut chunk, mut read) = (vec![0; 64 * 1024], 0);
    loop {
        if !progress(read, size) {
            drop(file);
            std::fs::remove_file(&partial)?;
            return Err(clanka_core::Error::Cancelled.into());
        }
        let n = body.read(&mut chunk).with_context(|| url.to_owned())?;
        if n == 0 {
            break;
        }
        file.write_all(&chunk[..n])?;
        read += n;
    }
    drop(file);
    let found = setup::sha256_file(&partial)?;
    if found != sha256 {
        std::fs::remove_file(&partial)?;
        anyhow::bail!("{url} is not the expected file: its SHA-256 is {found}, not {sha256}");
    }
    std::fs::rename(&partial, path)?;
    Ok(())
}

/// `[snapshots] keep`: how many automatic snapshots each companion keeps.
fn keep(paths: &Paths) -> Result<usize> {
    Ok(Config::load(paths)?.snapshots.keep)
}

/// A snapshot of companion `id`'s database, taken without opening it, as an
/// export's copy is. One taken by hand is always taken; an automatic one is
/// not with `[snapshots] keep = 0`, and prunes the automatic ones to `keep`.
pub fn take_snapshot(
    paths: &Paths,
    id: Uuid,
    reason: clanka_core::snapshot::Reason,
) -> Result<Option<Snapshot>> {
    use clanka_core::deps::{Clock, KeySource, SystemClock};
    let config = Config::load(paths)?;
    let key = Keys::new(paths, &config).key(id)?;
    let taken = clanka_core::snapshot::take(
        &paths.data,
        id,
        &key,
        reason,
        SystemClock.now_ms(),
        config.snapshots.keep,
    )?;
    taken.as_ref().map(wire).transpose()
}

/// `clanka doctor snapshots`: newest first, without opening the companion.
pub fn snapshots(paths: &Paths, id: Uuid) -> Result<Vec<Snapshot>> {
    wire(&clanka_core::snapshot::list(&paths.data, id)?)
}

/// `clanka doctor delete-snapshot`.
pub fn snapshot_remove(paths: &Paths, id: Uuid, name: &str) -> Result<()> {
    Ok(clanka_core::snapshot::remove(&paths.data, id, name)?)
}

/// What restoring snapshot `name` would undo; changes nothing.
pub fn restore_plan(c: &Companion, name: &str) -> Result<RestorePlan> {
    wire(&c.restore_plan(name)?)
}

/// `clanka doctor restore`: refused unless frozen. Every handle on the
/// companion, `c` included, must be opened again afterwards.
pub fn restore(paths: &Paths, c: &mut Companion, name: &str) -> Result<Restored> {
    let keep = keep(paths)?;
    wire(&c.restore(name, keep)?)
}

/// `clanka doctor reembed`: `rebuild` re-embeds the companion on the model
/// config.toml names (`Companion::reembed`). `progress` hears the memories
/// embedded of all of them and stops the rebuild by answering false, before
/// anything is swapped.
pub fn reembed(
    rebuild: impl FnOnce(&mut dyn FnMut(usize, usize) -> bool) -> Result<Companion>,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Reembedded> {
    // A companion with no memories hears no progress: it rebuilt none.
    let mut memories = 0;
    let companion = rebuild(&mut |done, total| {
        memories = total;
        progress(done, total)
    })?;
    Ok(Reembedded {
        model: companion.deps().embedder.model_id().to_owned(),
        memories,
        changed: companion.model_changed(),
    })
}

/// `clanka init`: a companion from a persona body, the template's when there
/// is none. A body that makes no soul.md is refused before `model` makes sure
/// of the embedding model, and nothing is made until it has.
pub fn init(
    paths: &Paths,
    name: &str,
    body: Option<&str>,
    model: &mut dyn FnMut() -> Result<()>,
) -> Result<Created> {
    let body = body.map_or_else(|| crate::soul::template_body(name), str::to_owned);
    let (id, text) = crate::soul::new_soul(name, &body)?;
    model()?;
    let soul = crate::soul::create(paths, id, &text)?;
    Ok(Created {
        soul: soul.display().to_string(),
        id,
    })
}

/// The files of an export directory.
const SOUL_FILE: &str = "soul.md";
const DB_FILE: &str = "companion.db";
const KEY_FILE: &str = "key";

/// `clanka export`: writes the companion to a new directory, its soul.md, a
/// snapshot of its database and the database key. A failed export removes
/// the directory again.
pub fn export(paths: &Paths, soul_path: &Path, dir: &Path) -> Result<Exported> {
    use clanka_core::deps::KeySource;
    if dir.exists() {
        return Err(refused(format!(
            "{} already exists; export to a new directory",
            dir.display()
        )));
    }
    let soul = Soul::load(soul_path)?;
    let id = soul.traits.id;
    let config = Config::load(paths)?;
    let key = Keys::new(paths, &config).key(id)?;

    let written = (|| -> Result<()> {
        // The key first: it makes the directory, which only you can enter.
        setup::write_private(dir, &dir.join(KEY_FILE), &key)
            .with_context(|| format!("writing {}", dir.join(KEY_FILE).display()))?;
        Companion::export(&paths.data, &soul, &key, &dir.join(DB_FILE))?;
        std::fs::copy(soul_path, dir.join(SOUL_FILE))
            .with_context(|| format!("copying {}", soul_path.display()))?;
        Ok(())
    })();
    // Half an export is no use, and it would leave the key lying in plain text.
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(dir);
        return Err(e.context(format!(
            "the export failed and {} was removed again",
            dir.display()
        )));
    }
    Ok(Exported {
        dir: dir.display().to_string(),
        name: soul.traits.name,
        id,
        lore: soul.traits.lore,
        lore_dir: config.lore(paths).dir.display().to_string(),
    })
}

/// `clanka import`: sets up the companion an export directory holds, its
/// key, its database and, last, its soul.md, so a failure never leaves a soul
/// without memory. `open` is the check that the key fits and the copy is
/// whole: a companion that does not open for a reason of its own is removed
/// again, while one that cannot be opened here (no embedding model, a setting
/// in config.toml) stays, unchecked. `progress` hears each phase.
pub fn import(
    paths: &Paths,
    dir: &Path,
    open: impl FnOnce(&Path) -> Result<Companion>,
    progress: &mut dyn FnMut(&str),
) -> Result<Imported> {
    let read = |name: &str| {
        let path = dir.join(name);
        std::fs::read_to_string(&path).with_context(|| {
            format!(
                "reading {}; is this a `clanka export` directory?",
                path.display()
            )
        })
    };
    let text = read(SOUL_FILE)?;
    let key = read(KEY_FILE)?;
    let soul = Soul::parse(&text).with_context(|| format!("{}/{SOUL_FILE}", dir.display()))?;
    let id = soul.traits.id;
    let source_db = dir.join(DB_FILE);
    if !source_db.is_file() {
        return Err(refused(format!(
            "no {DB_FILE} in {}; is this a `clanka export` directory?",
            dir.display()
        )));
    }

    let soul_path = paths.souls.join(format!("{id}.md"));
    let db = paths.data.join(format!("{id}.db"));
    // The write-ahead log counts: SQLite would replay one left behind by a
    // killed process into the imported database.
    let files = [
        soul_path.clone(),
        db.clone(),
        db.with_extension("db-wal"),
        db.with_extension("db-shm"),
    ];
    if let Some(path) = files.iter().find(|path| path.exists()) {
        return Err(refused(format!(
            "{} ({id}) is already here: {} exists. An import never overwrites. To replace the \
             companion, stop everything that has it open (clanka chat, clanka mcp, the Hermes \
             gateway), export it somewhere, then remove {}, {} and any -wal and -shm file \
             beside that database",
            soul.traits.name,
            path.display(),
            soul_path.display(),
            db.display()
        )));
    }

    let config = Config::load(paths)?;
    let keys = Keys::new(paths, &config);
    progress("Storing the key");
    keys.store(id, key.trim())?;
    let partial = db.with_extension("db.part");
    // Whatever goes wrong from here, nothing stays behind to block a retry.
    let remove = || {
        for path in files.iter().chain([&partial]) {
            let _ = std::fs::remove_file(path);
        }
        keys.forget(id);
    };
    progress("Copying the database");
    let placed = (|| -> Result<()> {
        std::fs::create_dir_all(&paths.data)?;
        std::fs::create_dir_all(&paths.souls)?;
        std::fs::copy(&source_db, &partial).with_context(|| format!("copying {DB_FILE}"))?;
        std::fs::rename(&partial, &db)?;
        std::fs::write(&soul_path, &text)
            .with_context(|| format!("writing {}", soul_path.display()))
    })();
    if let Err(e) = placed {
        remove();
        return Err(e.context(format!(
            "the import failed and what it had placed was removed again; {} is untouched",
            dir.display()
        )));
    }

    progress("Opening it to check it");
    let check = match open(&soul_path) {
        Ok(_) => Check::Opened,
        Err(e) => match e.downcast_ref::<clanka_core::Error>() {
            Some(clanka_core::Error::EmbedderChanged { stored, .. }) => Check::Reembed {
                stored: stored.clone(),
            },
            // The embedding model failed, or a file that is not the
            // import's: not the import.
            Some(clanka_core::Error::Embedder(_)) | None => Check::Unchecked {
                why: format!("{e:#}"),
            },
            Some(clanka_core::Error::Io { path, .. }) if !files.contains(path) => {
                Check::Unchecked {
                    why: format!("{e:#}"),
                }
            }
            // Wrong key, a broken copy, a database newer than this clanka.
            Some(_) => {
                remove();
                return Err(e.context(format!(
                    "the imported companion does not open, so it was removed again; {} is \
                     untouched",
                    dir.display()
                )));
            }
        },
    };
    // The import happened: a lore that does not read only names no grant.
    let lore = config.lore(paths);
    let ids = lore.ids().unwrap_or_default();
    Ok(Imported {
        soul: soul_path.display().to_string(),
        missing_lore: crate::lore::missing_grants(&soul, &ids),
        lore_dir: lore.dir.display().to_string(),
        name: soul.traits.name,
        id,
        check,
    })
}

/// Deletes what an export wrote in `dir`: its soul.md, database and key,
/// then the directory if that left it empty. Refuses, touching nothing, a
/// directory without a key or whose soul.md does not parse. When `keep` asks
/// and the companion is set up on this machine, the database is kept as a
/// snapshot first, under `[snapshots] keep`, and a snapshot that fails
/// refuses too, touching nothing. Answers the names it left, and the snapshot
/// it kept.
pub fn export_remove(paths: &Paths, dir: &Path, keep: bool) -> Result<ExportRemoved> {
    let soul = std::fs::read_to_string(dir.join(SOUL_FILE))
        .ok()
        .and_then(|t| Soul::parse(&t).ok());
    let Some(soul) = soul.filter(|_| dir.join(KEY_FILE).is_file()) else {
        return Err(refused(format!(
            "{} is no `clanka export` directory: it needs a {KEY_FILE} and a {SOUL_FILE} \
             that loads; nothing was deleted",
            dir.display()
        )));
    };
    let kept = match keep {
        true => keep_export(paths, soul.traits.id, &dir.join(DB_FILE)).map_err(|e| {
            refused(format!(
                "the export's database could not be kept as a snapshot ({e:#}), so \
                 nothing was deleted"
            ))
        })?,
        false => None,
    };
    for name in [SOUL_FILE, DB_FILE, KEY_FILE] {
        match std::fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(anyhow::Error::from(e)
                    .context(format!("deleting {}", dir.join(name).display())));
            }
            _ => {}
        }
    }
    let mut left: Vec<String> = std::fs::read_dir(dir)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_>>()?;
    left.sort();
    if left.is_empty() {
        std::fs::remove_dir(dir)?;
    }
    Ok(ExportRemoved { left, kept })
}

/// An export's database moved into the companion's snapshots. Nothing is
/// kept, and nothing failed, when the export has no database, the companion is
/// not set up here or `[snapshots] keep` is 0; any other way it is not kept is
/// an error.
fn keep_export(paths: &Paths, id: Uuid, db: &Path) -> Result<Option<Snapshot>> {
    use clanka_core::deps::KeySource;
    if !db.is_file() || !paths.data.join(format!("{id}.db")).is_file() {
        return Ok(None);
    }
    let config = Config::load(paths)?;
    let key = Keys::new(paths, &config).key(id)?;
    let kept = clanka_core::snapshot::adopt(&paths.data, id, &key, db, config.snapshots.keep)?;
    kept.as_ref().map(wire).transpose()
}

/// `clanka hermes restart`: `restart` restarts the Hermes gateway, and the
/// backend, so they open every companion again from what is on disk now.
/// Refused where the plugin is not installed: no gateway there runs clanka.
pub fn hermes_restart(
    installed: bool,
    restart: impl FnOnce() -> Result<Vec<String>>,
) -> Result<GatewayRestarted> {
    if !installed {
        return Err(refused(
            "the clanka plugin for Hermes is not installed on this machine, so no gateway \
             here has a companion open; nothing was restarted",
        ));
    }
    Ok(GatewayRestarted {
        restarted: restart()?,
    })
}

/// `clanka tidy`: the chores over `asked.soul`, or every companion and the
/// lore, run where `host` says. The passes are `crate::tidy`'s.
pub fn tidy(
    paths: &Paths,
    asked: &crate::tidy::Asked,
    host: &dyn crate::tidy::Host,
    log: &dyn clanka_core::diagnostics::Recorder,
) -> Result<TidyReport> {
    crate::tidy::report(paths, asked, host, log)
}

/// A `clanka eval` cases file.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cases {
    pub(crate) case: Vec<Case>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// What the user would say.
    query: String,
    /// Texts that should come up: each must appear, in any letter case, in a
    /// recalled memory's interpretation or facts.
    #[serde(default)]
    expect: Vec<String>,
    /// Texts that should not come up at all.
    #[serde(default)]
    reject: Vec<String>,
}

/// A cases file's TOML, refused when it would pass whatever recall does: no
/// case, a case that expects and rejects nothing, or an empty text, which
/// every memory holds.
pub fn eval_cases(toml_text: &str) -> Result<Cases> {
    let cases: Cases = toml::from_str(toml_text).map_err(|e| refused(e.to_string()))?;
    if cases.case.is_empty() {
        return Err(refused("no cases"));
    }
    for case in &cases.case {
        if case.expect.is_empty() && case.reject.is_empty() {
            return Err(refused(format!(
                "the case {:?} has neither `expect` nor `reject`",
                case.query
            )));
        }
        if case
            .expect
            .iter()
            .chain(&case.reject)
            .any(|t| t.trim().is_empty())
        {
            return Err(refused(format!(
                "the case {:?} has an empty text in `expect` or `reject`",
                case.query
            )));
        }
    }
    Ok(cases)
}

/// Each recalled memory as the text a case is matched against: its
/// interpretation and the values of its facts, one per line, in lower case.
/// The values only: as JSON, a brace or a fact's name would match too.
fn recalled_texts(found: &[clanka_core::Recalled]) -> Vec<String> {
    found
        .iter()
        .map(|r| {
            let mut text = r.memory.interpretation.clone();
            for value in r.memory.facts.values() {
                text.push('\n');
                match value.as_str() {
                    Some(said) => text.push_str(said),
                    None => text.push_str(&value.to_string()),
                }
            }
            text.to_lowercase()
        })
        .collect()
}

/// One case over the texts of what its query recalled, best first: where
/// each expected text came up, and each rejected one that did.
pub fn score(case: &Case, found: &[String]) -> EvalCase {
    let rank = |text: &str| {
        let text = text.to_lowercase();
        found.iter().position(|m| m.contains(&text)).map(|i| i + 1)
    };
    EvalCase {
        query: case.query.clone(),
        recalled: found.len(),
        expected: case
            .expect
            .iter()
            .map(|text| EvalText {
                text: text.clone(),
                rank: rank(text),
            })
            .collect(),
        unwanted: case
            .reject
            .iter()
            .filter_map(|text| {
                rank(text).map(|rank| EvalText {
                    text: text.clone(),
                    rank: Some(rank),
                })
            })
            .collect(),
    }
}

/// The report over scored cases: the totals and the mean reciprocal rank.
pub fn eval_report(cases: Vec<EvalCase>) -> EvalReport {
    let hits = cases.iter().flat_map(|c| &c.expected);
    let (mut found, mut expected, mut reciprocal) = (0, 0, 0.0);
    for hit in hits {
        expected += 1;
        if let Some(rank) = hit.rank {
            found += 1;
            reciprocal += 1.0 / rank as f64;
        }
    }
    let unwanted = cases.iter().map(|c| c.unwanted.len()).sum();
    EvalReport {
        cases,
        found,
        expected,
        mean_rank: if found == 0 {
            0.0
        } else {
            reciprocal / expected as f64
        },
        unwanted,
    }
}

/// `clanka eval`: each case's query recalled as `clanka recall` does, and
/// scored. `each` hears the 0-based case about to run and how many there
/// are; an error from it stops before that case.
pub fn eval(
    c: &Companion,
    cases: &Cases,
    each: &mut dyn FnMut(usize, usize) -> Result<()>,
) -> Result<EvalReport> {
    let mut scored = Vec::with_capacity(cases.case.len());
    for (i, case) in cases.case.iter().enumerate() {
        each(i, cases.case.len())?;
        let found = c.search(&case.query, c.ranking())?;
        scored.push(score(case, &recalled_texts(&found)));
    }
    Ok(eval_report(scored))
}

/// `clanka tics`: the prose tics in each reply.
pub fn tics(replies: &[&str]) -> Vec<ReplyTics> {
    use clanka_core::tics::Kind;
    let kind = |kind: Kind| match kind {
        Kind::Negation => TicKind::Negation,
        Kind::Label => TicKind::Label,
        Kind::Fragments => TicKind::Fragments,
        Kind::Maxim => TicKind::Maxim,
    };
    replies
        .iter()
        .map(|text| ReplyTics {
            tics: clanka_core::tics::in_prose(text)
                .into_iter()
                .map(|t| Tic {
                    kind: kind(t.kind),
                    quote: t.quote,
                })
                .collect(),
        })
        .collect()
}

/// A tic's kind as `clanka tics` names it.
pub fn tic_name(kind: TicKind) -> &'static str {
    use clanka_core::tics::Kind;
    match kind {
        TicKind::Negation => Kind::Negation,
        TicKind::Label => Kind::Label,
        TicKind::Fragments => Kind::Fragments,
        TicKind::Maxim => Kind::Maxim,
    }
    .name()
}

#[cfg(test)]
mod tests {
    use super::{Round, draft, draft_body};
    use clanka::setup::Paths;
    use clanka_core::deps::LlmRequest;

    const CLEAN: &str = "# Mara\n\nYou are Mara, a night-shift radiographer.\n\n## Core values\n\n\
                         - You say what the film shows, plainly.\n";

    #[test]
    fn a_draft_hears_its_warnings_back_until_it_is_clean() {
        let mut asked: Vec<LlmRequest> = Vec::new();
        let mut write = |request: &LlmRequest| {
            asked.push(request.clone());
            Ok(match asked.len() {
                1 => format!("{CLEAN}- TODO\n"),
                _ => format!("```markdown\n{CLEAN}```"),
            })
        };
        let mut heard = Vec::new();
        let (body, lint, used) = draft_body(&mut write, "Mara", "dry, kind", 2, &mut |round| {
            heard.push(match round {
                Round::Writing { round, of } => format!("writing {round}/{of}"),
                Round::Written {
                    round, warnings, ..
                } => format!("{round}: {warnings}"),
            });
            Ok(())
        })
        .unwrap();
        assert_eq!(used, 2, "the clean second round ends it before the third");
        assert_eq!(body, CLEAN.trim());
        assert!(lint.valid && lint.warnings.is_empty(), "{lint:?}");
        assert_eq!(heard, ["writing 1/3", "1: 2", "writing 2/3", "2: 0"]);
        // The second request carries the first body and what the lint said of it.
        let second = &asked[1].messages;
        assert_eq!(second.len(), 3);
        assert!(
            second[1].content.ends_with("- TODO"),
            "{:?}",
            second[1].content
        );
        assert!(second[2].content.contains("still to fill in: \"- TODO\""));

        // An error from progress stops the draft before the model is asked again.
        let mut calls = 0;
        let mut write = |_: &LlmRequest| {
            calls += 1;
            Ok(format!("{CLEAN}- TODO\n"))
        };
        let stopped = draft_body(
            &mut write,
            "Mara",
            "dry, kind",
            2,
            &mut |round| match round {
                Round::Writing { round: 2, .. } => anyhow::bail!("cancelled"),
                _ => Ok(()),
            },
        );
        assert_eq!(stopped.unwrap_err().to_string(), "cancelled");
        assert_eq!(calls, 1);

        // The last round is kept whatever its warnings.
        let mut write = |_: &LlmRequest| Ok(format!("{CLEAN}- TODO\n"));
        let (_, lint, used) = draft_body(&mut write, "Mara", "b", 1, &mut |_| Ok(())).unwrap();
        assert_eq!((used, lint.warnings.len()), (2, 2));
    }

    #[test]
    fn a_draft_makes_sure_of_the_model_before_its_first_round() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().to_owned();
        let paths = Paths {
            config: at.clone(),
            souls: at.clone(),
            data: at.clone(),
            models: at,
        };
        let mut rounds = 0;
        let error = draft(
            &paths,
            "Mara",
            "dry, kind",
            2,
            Some("exit 1"),
            &mut || anyhow::bail!("offline"),
            &mut |_| {
                rounds += 1;
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "offline");
        assert_eq!(rounds, 0, "no round was paid for");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
