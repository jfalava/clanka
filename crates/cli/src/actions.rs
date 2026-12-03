//! What clanka does for a person, one function per action, each returning the
//! data the action produced as `clanka-protocol` declares it. The commands
//! print it and `clanka rpc` sends it as JSON, so the two never differ.
//!
//! The core's own types reach the protocol's through JSON ([`wire`]), and the
//! protocol's refuse a field they don't know, so a change to one that the
//! other lacks fails the first test that runs the action.

use anyhow::Result;
use clanka::setup::Paths;
use clanka_core::model::{Section, SessionEnd};
use clanka_core::soul::Soul;
use clanka_core::{Companion, PersonaStatus};
use clanka_protocol::RpcError;
use clanka_protocol::model::{
    Deletion, Detail, Ended, FactIssue, Found, Listed, Memory, Mood, Overview, Reread, Rollback,
    RollbackPlan, SectionHistory, Session, WriteEntry,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// A core value as the protocol declares it.
pub fn wire<T: Serialize, U: DeserializeOwned>(value: &T) -> Result<U> {
    Ok(serde_json::from_value(serde_json::to_value(value)?)?)
}

/// A refusal the CLI prints and `clanka rpc` answers with its own code.
pub fn refused(message: impl Into<String>) -> anyhow::Error {
    RpcError::new(RpcError::REFUSED, message).into()
}

/// `clanka list`: every soul.md here, without opening a database.
pub fn list(paths: &Paths) -> Result<Vec<Listed>> {
    let listed = paths.soul_files()?.into_iter().map(|path| {
        let soul = path.display().to_string();
        match Soul::load(&path) {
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
    });
    Ok(listed.collect())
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
