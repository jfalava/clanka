//! The write path: sessions, the immutable transcript and memories.
//!
//! Every write checks the doctor's freeze and the accepted persona inside its
//! own IMMEDIATE transaction, so a freeze from another process applies to the
//! very next write. Embeddings are computed before the transaction opens, so
//! other processes never wait on the model.

use crate::companion::{ensure_embedder, ensure_writable, ensure_writable_by, log};
use crate::model::{Actor, Level, MemoryType, SessionEnd, Speaker, Status, Urgency};
use crate::{Companion, Error, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Map, Value, json};

/// Cosine similarity at or above which a new memory counts as a copy of an
/// active memory of the same type. MiniLM scores run high; tune on real data.
pub const DUPLICATE_SIMILARITY: f32 = 0.92;

/// What the writer (or the CLI) wants to remember.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryDraft {
    pub kind: MemoryType,
    pub level: Level,
    /// Checkable facts (names, dates, places). Immutable once written.
    pub facts: Map<String, Value>,
    pub interpretation: String,
    /// Turns that anchor the facts. Required whenever `facts` is not empty.
    pub source_turns: Vec<i64>,
    /// When what the memory is about was said. Left empty, it is the time of
    /// the last source turn, or nothing for a memory with no source turns.
    pub occurred_at: Option<i64>,
    /// Opinions only: how strongly the companion holds the stance, 0–1.
    pub strength: Option<f64>,
    /// Open threads only.
    pub urgency: Option<Urgency>,
    /// How the memory feels to the companion, −1 to 1. `None` is neutral.
    pub valence: Option<f64>,
    /// Made in a dream: a faint fragment without facts, or a seared memory
    /// an echo showed (see [`crate::dream`]). The schema holds it to those two.
    pub dreamt: bool,
}

impl MemoryDraft {
    pub fn new(kind: MemoryType, level: Level, interpretation: impl Into<String>) -> Self {
        Self {
            kind,
            level,
            facts: Map::new(),
            interpretation: interpretation.into(),
            source_turns: Vec::new(),
            occurred_at: None,
            strength: None,
            urgency: None,
            valence: None,
            dreamt: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Memory {
    pub id: i64,
    pub kind: MemoryType,
    pub level: Level,
    pub facts: Map<String, Value>,
    pub interpretation: String,
    pub status: Status,
    pub superseded_by: Option<i64>,
    pub occurred_at: Option<i64>,
    pub persona_hash: String,
    pub strength: Option<f64>,
    pub urgency: Option<Urgency>,
    /// When an open thread was closed.
    pub resolved_at: Option<i64>,
    pub valence: Option<f64>,
    /// Made in a dream: see [`MemoryDraft::dreamt`].
    pub dreamt: bool,
    pub recall_count: i64,
    pub last_recalled_session: Option<i64>,
    pub source_turns: Vec<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One entry of a memory's history: how it read after a change.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MemoryVersion {
    pub id: i64,
    pub interpretation: String,
    pub level: Level,
    pub persona_hash: String,
    /// What changed it: `written`, `drift`, `escalated`, `reinterpreted`,
    /// `cli` or `rollback`.
    pub reason: String,
    /// How far a drift moved it.
    pub drift_magnitude: Option<f64>,
    pub created_at: i64,
}

/// A turn a memory cites, as it was said.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceTurn {
    pub id: i64,
    pub session: i64,
    pub speaker: Speaker,
    pub content: String,
    /// A dream message shown as an echo of the past.
    pub echo: bool,
    pub created_at: i64,
    /// Taken out of the conversation by a rewind out of character: the
    /// transcript keeps it, and only a memory applied then cites it.
    pub hidden: bool,
}

/// What a hard delete removed besides the memory itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deleted {
    /// Source turns no other memory cited, now gone from the transcript.
    pub turns: Vec<i64>,
    /// The memory this one had superseded, which is current again.
    pub restored: Option<i64>,
}

/// What deleting a set of memories removes besides them: the answer of
/// [`Companion::delete_plan`] before, and of [`Companion::delete_memories`] after.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Deletion {
    /// Source turns no memory outside the set cites, gone from the transcript.
    pub turns: Vec<i64>,
    /// Memories outside the set that one in it had superseded, current again.
    pub restored: Vec<i64>,
    /// The snapshots taken since the first of them was written, which still
    /// hold it: a delete leaves them as they are.
    pub snapshots: Vec<String>,
}

/// The turns these memories cite that no other memory does: what deleting
/// them takes from the transcript. Together, two memories take a turn only
/// the two of them cite, which neither would take alone.
fn turns_only_cited_by(conn: &Connection, ids: &[i64]) -> Result<Vec<i64>> {
    let set = json!(ids).to_string();
    let turns = conn
        .prepare(
            "SELECT DISTINCT s.turn_id FROM memory_sources s
             WHERE s.memory_id IN (SELECT value FROM json_each(?1))
               AND NOT EXISTS (SELECT 1 FROM memory_sources o
                               WHERE o.turn_id = s.turn_id
                                 AND o.memory_id NOT IN (SELECT value FROM json_each(?1)))
             ORDER BY s.turn_id",
        )?
        .query_map([set], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(turns)
}

impl Companion {
    /// The open session, or a new one if the last one ended. Sessions end only
    /// at sleep or by the doctor, so every process shares the same open session.
    pub fn open_session(&mut self) -> Result<i64> {
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_writable(&tx, &self.soul.hash)?;
        let open: Option<i64> = tx
            .query_row(
                "SELECT id FROM sessions WHERE ended_at IS NULL ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let id = match open {
            Some(id) => id,
            None => {
                tx.execute("INSERT INTO sessions (started_at) VALUES (?1)", [now])?;
                tx.last_insert_rowid()
            }
        };
        tx.commit()?;
        Ok(id)
    }

    /// The open session, if something was said in it: what sleep would end.
    /// `None` when the companion is already asleep or nothing has happened yet,
    /// so a host that sleeps at its own conversation boundaries never calls
    /// the model over an empty night.
    pub fn session_in_progress(&self) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT s.id FROM sessions s WHERE s.ended_at IS NULL
                 AND EXISTS (SELECT 1 FROM kept_turns WHERE session_id = s.id)
                 ORDER BY s.id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// When the last message of `session` was said, in milliseconds since
    /// the Unix epoch; `None` when nothing was.
    pub fn last_turn_at(&self, session: i64) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT max(created_at) FROM kept_turns WHERE session_id = ?1",
            [session],
            |r| r.get(0),
        )?)
    }

    /// Not gated by the freeze: the doctor ends sessions while writes are frozen.
    pub fn end_session(&mut self, session: i64, by: SessionEnd) -> Result<()> {
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_open(&tx, session)?;
        tx.execute(
            "UPDATE sessions SET ended_at = ?1, ended_by = ?2 WHERE id = ?3",
            params![now, by, session],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Ends the conversation or the dream at once, for sleep or waking to
    /// consolidate behind it ([`Companion::consolidate`]): the next message
    /// starts a new conversation whether or not that pass has run. Not gated
    /// by the freeze, like [`Companion::end_session`].
    pub fn close_night(&mut self, session: i64) -> Result<()> {
        self.end_session(session, SessionEnd::Sleep)?;
        if self.dream == Some(session) {
            self.dream = None;
        }
        Ok(())
    }

    /// Nights and dreams that ended and wait for sleep or waking, oldest
    /// first; one whose pass failed [`CONSOLIDATION_ATTEMPTS`] times is left.
    pub fn unconsolidated(&self) -> Result<Vec<i64>> {
        Ok(self
            .conn
            .prepare(
                "SELECT id FROM sessions WHERE ended_by = 'sleep' AND consolidated_at IS NULL
                   AND consolidation_attempts < ?1 ORDER BY id",
            )?
            .query_map([CONSOLIDATION_ATTEMPTS], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Sleeps on every night, and wakes from every dream, that ended and
    /// waits for it, oldest first. Long-running (it calls the model). Stops at
    /// the first that fails; it waits for the next call, a few times at most.
    ///
    /// Lore rides behind it: lines a lock kept back are appended, a night
    /// with an entry open gets its goodnight exchange reflected on for lore
    /// first, and the keeper folds each entry the night added to once it has
    /// grown (see [`crate::lore`]). None of that can fail the night.
    pub fn consolidate(&mut self) -> Result<Vec<Consolidated>> {
        let _ = self.flush_lore();
        let mut done = Vec::new();
        for session in self.unconsolidated()? {
            done.push(if crate::dream::is_dream(&self.conn, session)? {
                Consolidated::Woke(self.wake(session)?)
            } else {
                let _ = self.reflect_goodnight(session);
                Consolidated::Slept(self.sleep(session)?)
            });
            let _ = self.keep_lore(session);
        }
        Ok(done)
    }

    /// Appends to the immutable transcript.
    pub fn record_turn(&mut self, session: i64, speaker: Speaker, content: &str) -> Result<i64> {
        self.insert_turn(session, speaker, content, false)
    }

    /// Appends a message of the user's to a dream as an echo: a scene from the
    /// past. Only what an echo showed can survive the dream.
    pub fn record_echo(&mut self, session: i64, content: &str) -> Result<i64> {
        self.insert_turn(session, Speaker::User, content, true)
    }

    /// Whether the session's last message is the user's: the reply to it
    /// never came (its model failed, or the host never passed it on).
    pub fn unanswered(&self, session: i64) -> Result<bool> {
        let last: Option<Speaker> = self
            .conn
            .query_row(
                "SELECT role FROM kept_turns WHERE session_id = ?1 ORDER BY id DESC LIMIT 1",
                [session],
                |r| r.get(0),
            )
            .optional()?;
        Ok(last == Some(Speaker::User))
    }

    fn insert_turn(
        &mut self,
        session: i64,
        speaker: Speaker,
        content: &str,
        echo: bool,
    ) -> Result<i64> {
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_writable(&tx, &self.soul.hash)?;
        ensure_open(&tx, session)?;
        if echo && !crate::dream::is_dream(&tx, session)? {
            return Err(Error::Invalid(format!(
                "session {session} is no dream; echoes happen only in dreams"
            )));
        }
        tx.execute(
            "INSERT INTO turns (session_id, role, content, created_at, echo) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![session, speaker, content, now, echo],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    /// Writes a new memory with its version, sources, vector and log entry, all
    /// or nothing. Refuses a near-duplicate of an active memory of the same type.
    pub fn write(&mut self, actor: Actor, draft: &MemoryDraft) -> Result<i64> {
        validate(draft)?;
        let embedding = self.embed(&draft.interpretation)?;
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_writable_by(&tx, &self.soul.hash, actor)?;
        ensure_embedder(&tx, self.deps.embedder.model_id())?;
        let id = insert(
            &tx,
            actor,
            draft,
            &embedding,
            &self.soul.hash,
            now,
            None,
            self.duplicate_similarity,
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Replaces an active memory with a new one of the same type. The old one
    /// keeps its exact text and becomes the past. This is the only way facts
    /// change. A seared memory is never replaced: the model is who calls this, and
    /// what replaced it would be recalled in its place.
    pub fn supersede(&mut self, actor: Actor, old: i64, draft: &MemoryDraft) -> Result<i64> {
        validate(draft)?;
        let embedding = self.embed(&draft.interpretation)?;
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_writable_by(&tx, &self.soul.hash, actor)?;
        ensure_embedder(&tx, self.deps.embedder.model_id())?;
        let (kind, status, level): (MemoryType, Status, Level) = tx
            .query_row(
                "SELECT type, status, level FROM memories WHERE id = ?1",
                [old],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or(Error::NotFound(old))?;
        if status == Status::Superseded {
            return Err(Error::Invalid(format!(
                "memory {old} is already superseded"
            )));
        }
        if level == Level::Seared {
            return Err(Error::Seared(old));
        }
        if kind != draft.kind {
            return Err(Error::Invalid(format!(
                "memory {old} is a {}, not a {}",
                kind.as_str(),
                draft.kind.as_str()
            )));
        }
        let new = insert(
            &tx,
            actor,
            draft,
            &embedding,
            &self.soul.hash,
            now,
            Some(old),
            self.duplicate_similarity,
        )?;
        tx.execute(
            "UPDATE memories SET status = 'superseded', superseded_by = ?1, updated_at = ?2 WHERE id = ?3",
            params![new, now, old],
        )?;
        log(
            &tx,
            actor.as_str(),
            "supersede",
            "memory",
            Some(old),
            &json!({ "by": new }),
            now,
        )?;
        tx.commit()?;
        Ok(new)
    }

    /// The companion can only raise a level; the CLI can set any level. Nobody
    /// changes a seared memory.
    pub fn set_level(&mut self, actor: Actor, id: i64, level: Level) -> Result<()> {
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_writable_by(&tx, &self.soul.hash, actor)?;
        let (current, interpretation): (Level, String) = tx
            .query_row(
                "SELECT level, interpretation FROM memories WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::NotFound(id))?;
        if current == Level::Seared {
            return Err(Error::Seared(id));
        }
        if level == current {
            return Ok(());
        }
        if !matches!(actor, Actor::Cli | Actor::Ooc) && level < current {
            return Err(Error::LevelDown {
                current,
                requested: level,
            });
        }
        tx.execute(
            "UPDATE memories SET level = ?1, updated_at = ?2 WHERE id = ?3",
            params![level, now, id],
        )?;
        let reason = match actor {
            Actor::Writer | Actor::Sleep => "escalated",
            Actor::Cli => "cli",
            Actor::Ooc => "ooc",
        };
        tx.execute(
            "INSERT INTO memory_versions (memory_id, interpretation, level, persona_hash, reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, interpretation, level, self.soul.hash, reason, now],
        )?;
        let change = json!({ "from": current.as_str(), "to": level.as_str() });
        log(
            &tx,
            actor.as_str(),
            "set_level",
            "memory",
            Some(id),
            &change,
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Closes an open thread. It stays a memory; it just stops chasing the user.
    pub fn resolve_thread(&mut self, actor: Actor, id: i64) -> Result<()> {
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_writable_by(&tx, &self.soul.hash, actor)?;
        let (kind, status, resolved): (MemoryType, Status, Option<i64>) = tx
            .query_row(
                "SELECT type, status, resolved_at FROM memories WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or(Error::NotFound(id))?;
        if kind != MemoryType::OpenThread {
            return Err(Error::Invalid(format!(
                "memory {id} is a {}, not an open thread",
                kind.as_str()
            )));
        }
        if status == Status::Superseded || resolved.is_some() {
            return Err(Error::Invalid(format!(
                "thread {id} is already closed or superseded"
            )));
        }
        tx.execute(
            "UPDATE memories SET resolved_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        log(
            &tx,
            actor.as_str(),
            "resolve_thread",
            "memory",
            Some(id),
            &json!({}),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Rewrites a memory's interpretation as it drifts in the companion's sleep, with the
    /// seed and magnitude that set how far, so the doctor can explain it.
    /// Facts never drift and seared memories never change.
    pub(crate) fn drift_memory(
        &mut self,
        session: i64,
        id: i64,
        interpretation: &str,
        seed: u64,
        magnitude: f64,
    ) -> Result<()> {
        if interpretation.trim().is_empty() {
            return Err(Error::Invalid("interpretation is empty".into()));
        }
        let embedding = self.embed(interpretation)?;
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_writable(&tx, &self.soul.hash)?;
        ensure_embedder(&tx, self.deps.embedder.model_id())?;
        let (level, status): (Level, Status) = tx
            .query_row(
                "SELECT level, status FROM memories WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::NotFound(id))?;
        if level == Level::Seared {
            return Err(Error::Seared(id));
        }
        if status == Status::Superseded {
            return Err(Error::Invalid(format!("memory {id} is superseded")));
        }
        tx.execute(
            "INSERT INTO drift_events (session_id, memory_id, seed, magnitude, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![session, id, seed.to_string(), magnitude, now],
        )?;
        let event = tx.last_insert_rowid();
        let rewrite = Rewrite {
            id,
            interpretation,
            embedding: &embedding,
            reason: "drift",
            drift_event: Some(event),
        };
        rewrite_interpretation(&tx, &rewrite, &self.soul.hash, now)?;
        let summary = json!({ "magnitude": magnitude, "drift_event": event });
        log(
            &tx,
            Actor::Sleep.as_str(),
            "drift",
            "memory",
            Some(id),
            &summary,
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The CLI's hard delete. Removes the memory, its versions, drift events and
    /// vector, and the turns it cited that no other memory cites. Works on seared
    /// memories and while the doctor's freeze is on: deleting is yours alone.
    /// If the memory had replaced another, that one is current again.
    pub fn delete_memory(&mut self, id: i64) -> Result<Deleted> {
        self.delete_memory_by(Actor::Cli, id)
    }

    /// [`Companion::delete_memory`], logged as `actor`'s: the user's from the
    /// CLI, or applied out of character, which deletes only then.
    pub(crate) fn delete_memory_by(&mut self, actor: Actor, id: i64) -> Result<Deleted> {
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if actor == Actor::Ooc {
            crate::ooc::ensure_ooc(&tx, &self.soul.hash)?;
        }
        let found = tx
            .query_row("SELECT 1 FROM memories WHERE id = ?1", [id], |_| Ok(()))
            .optional()?;
        found.ok_or(Error::NotFound(id))?;

        let own_turns = turns_only_cited_by(&tx, &[id])?;
        let restored = remove_memory(&tx, id, now)?;
        for turn in &own_turns {
            tx.execute("DELETE FROM turns WHERE id = ?1", [turn])?;
        }
        // The log keeps that a delete happened, never what was deleted.
        let report = json!({ "turns_deleted": own_turns.len(), "restored": restored });
        log(
            &tx,
            actor.as_str(),
            "delete",
            "memory",
            Some(id),
            &report,
            now,
        )?;
        tx.commit()?;
        Ok(Deleted {
            turns: own_turns,
            restored,
        })
    }

    /// What [`Companion::delete_memories`] would remove besides these
    /// memories, without removing anything. Refuses a memory that is not there.
    pub fn delete_plan(&self, ids: &[i64]) -> Result<Deletion> {
        for &id in ids {
            self.conn
                .query_row("SELECT 1 FROM memories WHERE id = ?1", [id], |_| Ok(()))
                .optional()?
                .ok_or(Error::NotFound(id))?;
        }
        let set = json!(ids).to_string();
        let restored = self
            .conn
            .prepare(
                "SELECT id FROM memories
                 WHERE superseded_by IN (SELECT value FROM json_each(?1))
                   AND id NOT IN (SELECT value FROM json_each(?1))
                 ORDER BY id",
            )?
            .query_map([set], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Deletion {
            turns: turns_only_cited_by(&self.conn, ids)?,
            restored,
            snapshots: self.snapshots_holding(ids)?,
        })
    }

    /// The snapshots taken at or after the first of these memories, or of the
    /// turns only they cite, was written: a memory is written after the turns
    /// it cites, and a delete takes those turns too.
    fn snapshots_holding(&self, ids: &[i64]) -> Result<Vec<String>> {
        let turns = turns_only_cited_by(&self.conn, ids)?;
        let first: Option<i64> = self.conn.query_row(
            "SELECT min(at) FROM (
                 SELECT created_at AS at FROM memories
                  WHERE id IN (SELECT value FROM json_each(?1))
                 UNION ALL
                 SELECT created_at FROM turns WHERE id IN (SELECT value FROM json_each(?2)))",
            [json!(ids).to_string(), json!(turns).to_string()],
            |r| r.get(0),
        )?;
        let Some(first) = first else {
            return Ok(Vec::new());
        };
        Ok(crate::snapshot::list(self.data_dir(), self.id())?
            .into_iter()
            .filter(|s| s.taken_at >= first)
            .map(|s| s.name)
            .collect())
    }

    /// [`Companion::delete_memory`] for several, newest first, so a memory
    /// goes before the one it had replaced. A memory that is not there stops
    /// it, and the ones deleted before it stay deleted.
    pub fn delete_memories(&mut self, ids: &[i64]) -> Result<Deletion> {
        let mut doomed = ids.to_vec();
        doomed.sort_unstable_by(|a, b| b.cmp(a));
        doomed.dedup();
        let mut report = Deletion {
            snapshots: self.snapshots_holding(&doomed)?,
            ..Deletion::default()
        };
        for &id in &doomed {
            let deleted = self.delete_memory(id)?;
            report.turns.extend(deleted.turns);
            report.restored.extend(deleted.restored);
        }
        // One restored on the way and then deleted itself is not current again.
        report.restored.retain(|id| !doomed.contains(id));
        report.turns.sort_unstable();
        report.restored.sort_unstable();
        Ok(report)
    }

    /// Everything the companion currently holds, oldest first: active memories,
    /// open threads included.
    pub fn active_memories(&self) -> Result<Vec<Memory>> {
        let ids: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM memories WHERE status = 'active' ORDER BY id")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        ids.into_iter().map(|id| self.memory(id)).collect()
    }

    /// Every memory, superseded ones included, oldest first. For looking
    /// through the whole memory at once, where [`Companion::memory`] per ID
    /// would run two queries each.
    pub fn memories(&self) -> Result<Vec<Memory>> {
        let mut memories = self
            .conn
            .prepare(&format!(
                "SELECT {MEMORY_COLUMNS} FROM memories ORDER BY id"
            ))?
            .query_map([], read_memory)?
            .map(|row| with_facts(row?))
            .collect::<Result<Vec<_>>>()?;
        // Both lists are in ID order, so one pass hands each memory its turns.
        let mut sources = self
            .conn
            .prepare("SELECT memory_id, turn_id FROM memory_sources ORDER BY memory_id, turn_id")?;
        let mut rows = sources.query([])?;
        let mut at = 0;
        while let Some(row) = rows.next()? {
            let (memory, turn): (i64, i64) = (row.get(0)?, row.get(1)?);
            while memories.get(at).is_some_and(|m| m.id < memory) {
                at += 1;
            }
            if let Some(m) = memories.get_mut(at).filter(|m| m.id == memory) {
                m.source_turns.push(turn);
            }
        }
        Ok(memories)
    }

    pub fn memory(&self, id: i64) -> Result<Memory> {
        let mut memory = self
            .conn
            .query_row(
                &format!("SELECT {MEMORY_COLUMNS} FROM memories WHERE id = ?1"),
                [id],
                read_memory,
            )
            .optional()?
            .ok_or(Error::NotFound(id))
            .and_then(with_facts)?;
        let mut sources = self
            .conn
            .prepare("SELECT turn_id FROM memory_sources WHERE memory_id = ?1 ORDER BY turn_id")?;
        memory.source_turns = sources
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(memory)
    }

    /// A memory's history, oldest first: how it read when it was written and
    /// after each change since.
    pub fn memory_versions(&self, id: i64) -> Result<Vec<MemoryVersion>> {
        let mut stmt = self.conn.prepare(
            "SELECT v.id, v.interpretation, v.level, v.persona_hash, v.reason, d.magnitude,
                    v.created_at
             FROM memory_versions v LEFT JOIN drift_events d ON d.id = v.drift_event_id
             WHERE v.memory_id = ?1 ORDER BY v.id",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok(MemoryVersion {
                id: r.get(0)?,
                interpretation: r.get(1)?,
                level: r.get(2)?,
                persona_hash: r.get(3)?,
                reason: r.get(4)?,
                drift_magnitude: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The turns a memory cites, in the order they were said, with everything
    /// in them: what was said out of the companion's earshot too.
    pub fn source_turns(&self, id: i64) -> Result<Vec<SourceTurn>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.session_id, t.role, t.content, t.echo, t.created_at,
                    t.id IN (SELECT turn_id FROM hidden_turns)
             FROM memory_sources s JOIN turns t ON t.id = s.turn_id
             WHERE s.memory_id = ?1 ORDER BY t.id",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok(SourceTurn {
                id: r.get(0)?,
                session: r.get(1)?,
                speaker: r.get(2)?,
                content: r.get(3)?,
                echo: r.get(4)?,
                created_at: r.get(5)?,
                hidden: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// One vector as sqlite-vec's little-endian f32 blob.
    ///
    /// Refuses when the stored vectors no longer come from this handle's
    /// model: the doctor re-embedded from another process since it opened, and
    /// a vector from the old model would sit among the new ones as noise.
    pub(crate) fn embed(&self, text: &str) -> Result<Vec<u8>> {
        let current = self.deps.embedder.model_id();
        if let Some(stored) = crate::companion::meta(&self.conn, "embedder_model")?
            && stored != current
        {
            return Err(Error::EmbedderChanged {
                stored,
                current: current.to_owned(),
            });
        }
        let embedder = &self.deps.embedder;
        let vector = embedder
            .embed(&[text])?
            .pop()
            .ok_or_else(|| Error::Embedder("expected one vector, got none".into()))?;
        crate::companion::blob(&vector, embedder.dimensions())
    }
}

/// A memory's columns, in the order [`read_memory`] reads them.
const MEMORY_COLUMNS: &str = "id, type, level, facts, interpretation, status, superseded_by, \
    occurred_at, persona_hash, strength, urgency, created_at, updated_at, valence, recall_count, \
    last_recalled_session, resolved_at, dreamt";

/// One row of [`MEMORY_COLUMNS`] as a memory without its facts and source
/// turns, and the facts as the JSON text stored.
fn read_memory(r: &rusqlite::Row<'_>) -> rusqlite::Result<(Memory, String)> {
    let memory = Memory {
        id: r.get(0)?,
        kind: r.get(1)?,
        level: r.get(2)?,
        facts: Map::new(),
        interpretation: r.get(4)?,
        status: r.get(5)?,
        superseded_by: r.get(6)?,
        occurred_at: r.get(7)?,
        persona_hash: r.get(8)?,
        strength: r.get(9)?,
        urgency: r.get(10)?,
        resolved_at: r.get(16)?,
        valence: r.get(13)?,
        dreamt: r.get(17)?,
        recall_count: r.get(14)?,
        last_recalled_session: r.get(15)?,
        source_turns: Vec::new(),
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
    };
    Ok((memory, r.get(3)?))
}

fn with_facts((mut memory, facts): (Memory, String)) -> Result<Memory> {
    memory.facts = serde_json::from_str(&facts)
        .map_err(|e| Error::Invalid(format!("memory {} facts: {e}", memory.id)))?;
    Ok(memory)
}

/// What the companion heard of a turn: the text without its out-of-earshot
/// spans, each between a pair of `||`. A `||` with no pair is just text. Memory
/// reads the user's words through this, so nothing said out of earshot is ever
/// kept; the transcript keeps them whole, for an echo to reveal.
pub fn heard(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut cut = false;
    while let Some(start) = rest.find("||") {
        let Some(len) = rest[start + 2..].find("||") else {
            break;
        };
        out.push_str(&rest[..start]);
        rest = &rest[start + 2 + len + 2..];
        cut = true;
        // One space is left between the words the span stood between.
        if out.ends_with(char::is_whitespace) {
            rest = rest.trim_start_matches([' ', '\t']);
        }
    }
    out.push_str(rest);
    if cut { out.trim().to_owned() } else { out }
}

/// Whether some of the text was said out of the companion's earshot.
pub fn has_unheard(text: &str) -> bool {
    heard(text) != text
}

/// Removes a memory, its vector and (by cascade) its versions, sources and
/// drift events. Whatever it had superseded is current again; that one's ID is returned.
pub(crate) fn remove_memory(tx: &Connection, id: i64, now: i64) -> Result<Option<i64>> {
    let restored: Option<i64> = tx
        .query_row(
            "SELECT id FROM memories WHERE superseded_by = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(old) = restored {
        tx.execute(
            "UPDATE memories SET status = 'active', superseded_by = NULL, updated_at = ?1 WHERE id = ?2",
            params![now, old],
        )?;
    }
    // vec0 is a virtual table, so it isn't part of the foreign-key cascade.
    tx.execute("DELETE FROM memory_vectors WHERE memory_id = ?1", [id])?;
    tx.execute("DELETE FROM memories WHERE id = ?1", [id])?;
    Ok(restored)
}

/// A new interpretation for a memory, with the vector to match.
pub(crate) struct Rewrite<'a> {
    pub id: i64,
    pub interpretation: &'a str,
    pub embedding: &'a [u8],
    /// The memory_versions reason: drift or reinterpreted.
    pub reason: &'static str,
    pub drift_event: Option<i64>,
}

/// Replaces the interpretation and records the version and the new vector.
/// The schema refuses this for seared memories.
pub(crate) fn rewrite_interpretation(
    tx: &Connection,
    w: &Rewrite,
    persona_hash: &str,
    now: i64,
) -> Result<()> {
    tx.execute(
        "UPDATE memories SET interpretation = ?1, persona_hash = ?2, updated_at = ?3 WHERE id = ?4",
        params![w.interpretation, persona_hash, now, w.id],
    )?;
    tx.execute(
        "INSERT INTO memory_versions (memory_id, interpretation, level, persona_hash, reason, drift_event_id, created_at)
         SELECT id, interpretation, level, ?1, ?2, ?3, ?4 FROM memories WHERE id = ?5",
        params![persona_hash, w.reason, w.drift_event, now, w.id],
    )?;
    // vec0 rows are replaced, not updated in place.
    tx.execute("DELETE FROM memory_vectors WHERE memory_id = ?1", [w.id])?;
    tx.execute(
        "INSERT INTO memory_vectors (memory_id, embedding) VALUES (?1, ?2)",
        params![w.id, w.embedding],
    )?;
    Ok(())
}

pub(crate) fn validate(draft: &MemoryDraft) -> Result<()> {
    let invalid = |msg: &str| Err(Error::Invalid(msg.to_owned()));
    if draft.interpretation.trim().is_empty() {
        return invalid("interpretation is empty");
    }
    if !draft.facts.is_empty() && draft.source_turns.is_empty() {
        return invalid("facts must cite the turns they come from");
    }
    match (draft.kind == MemoryType::Opinion, draft.strength) {
        (true, None) => return invalid("an opinion needs a strength"),
        (false, Some(_)) => return invalid("only opinions have a strength"),
        (true, Some(s)) if !(0.0..=1.0).contains(&s) => return invalid("strength must be 0–1"),
        _ => {}
    }
    if draft.valence.is_some_and(|v| !(-1.0..=1.0).contains(&v)) {
        return invalid("valence must be −1–1");
    }
    if (draft.kind == MemoryType::OpenThread) != draft.urgency.is_some() {
        return invalid("open threads, and only open threads, have an urgency");
    }
    Ok(())
}

pub(crate) fn ensure_open(conn: &Connection, session: i64) -> Result<()> {
    let ended: Option<Option<i64>> = conn
        .query_row(
            "SELECT ended_at FROM sessions WHERE id = ?1",
            [session],
            |r| r.get(0),
        )
        .optional()?;
    match ended {
        None => Err(Error::Invalid(format!("session {session} does not exist"))),
        Some(Some(_)) => Err(Error::SessionClosed(session)),
        Some(None) => Ok(()),
    }
}

/// What one pass of [`Companion::consolidate`] made of a night or a dream.
#[derive(Debug, Clone, PartialEq)]
pub enum Consolidated {
    Slept(crate::SleepReport),
    Woke(crate::WakeReport),
}

/// Most failed passes over one night before it is left unconsolidated.
pub const CONSOLIDATION_ATTEMPTS: i64 = 3;

/// For sleep or waking: whether `session` is still open (`true`) or closed
/// and waiting for its pass (`false`). One already consolidated, dropped or
/// ended by the doctor is refused.
pub(crate) fn to_consolidate(conn: &Connection, session: i64) -> Result<bool> {
    if ensure_open(conn, session).is_ok() {
        return Ok(true);
    }
    let waiting: Option<bool> = conn
        .query_row(
            "SELECT ended_by = 'sleep' AND consolidated_at IS NULL FROM sessions WHERE id = ?1",
            [session],
            |r| r.get(0),
        )
        .optional()?;
    match waiting {
        None => Err(Error::Invalid(format!("session {session} does not exist"))),
        Some(false) => Err(Error::SessionClosed(session)),
        Some(true) => Ok(false),
    }
}

/// Counts a failed pass over `session` when the model failed it: past
/// [`CONSOLIDATION_ATTEMPTS`] the night is left. Anything else (a freeze, a
/// database error) isn't the night's fault and doesn't count.
pub(crate) fn count_failed_pass(conn: &Connection, session: i64, error: &Error) {
    if matches!(error, Error::Llm(_)) {
        let _ = conn.execute(
            "UPDATE sessions SET consolidation_attempts = consolidation_attempts + 1
             WHERE id = ?1 AND ended_by = 'sleep' AND consolidated_at IS NULL",
            [session],
        );
    }
}

/// Marks `session` consolidated: its night is slept on, or its dream woken from.
pub(crate) fn mark_consolidated(conn: &Connection, session: i64, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE sessions SET consolidated_at = ?1 WHERE id = ?2",
        params![now, session],
    )?;
    Ok(())
}

/// The memory_versions reason of a memory's first version: what the user
/// applied out of character says so, as every change made then does.
fn written(actor: Actor) -> &'static str {
    match actor {
        Actor::Ooc => "ooc",
        Actor::Writer | Actor::Sleep | Actor::Cli => "written",
    }
}

/// `replaces` is left out of the duplicate check: a supersede is meant to be similar.
#[allow(clippy::too_many_arguments)]
fn insert(
    tx: &Transaction,
    actor: Actor,
    draft: &MemoryDraft,
    embedding: &[u8],
    persona_hash: &str,
    now: i64,
    replaces: Option<i64>,
    duplicate_similarity: f32,
) -> Result<i64> {
    let mut turns = draft.source_turns.clone();
    turns.sort_unstable();
    turns.dedup();
    // A memory written late (a reflection caught up days after the exchange)
    // still happened when its last source turn was said.
    let mut occurred_at = draft.occurred_at;
    for &turn in &turns {
        let said: Option<i64> = tx
            .query_row("SELECT created_at FROM turns WHERE id = ?1", [turn], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(said) = said else {
            return Err(Error::Invalid(format!("source turn {turn} does not exist")));
        };
        if draft.occurred_at.is_none() {
            occurred_at = occurred_at.max(Some(said));
        }
    }

    // Compared against every active memory of the type, not the nearest few of
    // all vectors: superseded and other-type memories can crowd a copy out of
    // those. One type's active memories are few enough to read each vector.
    let nearest: Option<(i64, f64)> = tx
        .query_row(
            "SELECT m.id, 1 - vec_distance_cosine(v.embedding, ?1) AS similarity
             FROM memories m JOIN memory_vectors v ON v.memory_id = m.id
             WHERE m.status = 'active' AND m.type = ?2 AND m.id IS NOT ?3
             ORDER BY similarity DESC LIMIT 1",
            params![embedding, draft.kind, replaces],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((existing, similarity)) = nearest
        && similarity as f32 >= duplicate_similarity
    {
        return Err(Error::Duplicate {
            existing,
            similarity: similarity as f32,
        });
    }

    tx.execute(
        "INSERT INTO memories (type, level, facts, interpretation, occurred_at, persona_hash,
                               strength, urgency, valence, created_at, updated_at, dreamt)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            draft.kind,
            draft.level,
            Value::Object(draft.facts.clone()).to_string(),
            draft.interpretation,
            occurred_at,
            persona_hash,
            draft.strength,
            draft.urgency,
            draft.valence,
            now,
            now,
            draft.dreamt
        ],
    )?;
    let id = tx.last_insert_rowid();
    for turn in turns {
        tx.execute(
            "INSERT INTO memory_sources (memory_id, turn_id) VALUES (?1, ?2)",
            [id, turn],
        )?;
    }
    tx.execute(
        "INSERT INTO memory_versions (memory_id, interpretation, level, persona_hash, reason, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, draft.interpretation, draft.level, persona_hash, written(actor), now],
    )?;
    tx.execute(
        "INSERT INTO memory_vectors (memory_id, embedding) VALUES (?1, ?2)",
        params![id, embedding],
    )?;
    let summary = json!({ "type": draft.kind.as_str(), "level": draft.level.as_str() });
    log(
        tx,
        actor.as_str(),
        "write",
        "memory",
        Some(id),
        &summary,
        now,
    )?;
    Ok(id)
}
