use crate::deps::Embedder;
use crate::memory::DUPLICATE_SIMILARITY;
use crate::recall::Ranking;
use crate::snapshot::{self, Reason, Snapshot};
use crate::soul::Soul;
use crate::{Deps, Error, Result, db};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// What a restore would do.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RestorePlan {
    pub snapshot: Snapshot,
    /// Memories and turns written since the snapshot was taken, which go.
    pub memories: usize,
    pub turns: usize,
    /// Write-log entries since: every change, edits and repairs included.
    pub writes: usize,
}

/// What a restore did: the snapshot restored, and the one taken of what it replaced.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Restored {
    pub from: Snapshot,
    pub kept: Snapshot,
}

/// The conversation's default allowance, in estimated tokens: about 48,000
/// real tokens of English, which fits a model with a 128,000-token window.
pub const SESSION_TOKENS: usize = 64_000;

/// The memory budget a turn is assembled in by default, in estimated tokens:
/// with [`SESSION_TOKENS`], the lore's allotment and the reply it still fits
/// a model with a 128,000-token window.
pub const MEMORY_TOKENS: usize = 16_000;

/// One companion: its soul.md and its database file `<data_dir>/<id>.db`.
///
/// Several processes may hold a handle to the same companion at once, so any
/// state they must agree on (the doctor's freeze, the accepted persona) lives in
/// the database and is read on each call, never cached here.
pub struct Companion {
    pub(crate) conn: Connection,
    pub(crate) soul: Soul,
    soul_path: PathBuf,
    db_path: PathBuf,
    /// Which file the database was when this handle opened it.
    db_file: FileId,
    pub(crate) deps: Deps,
    persona: PersonaStatus,
    ranking: Ranking,
    pub(crate) duplicate_similarity: f32,
    /// Estimated tokens of conversation a session holds before the companion
    /// is too tired to go on; also how much of the night sleep and waking read.
    pub(crate) session_tokens: usize,
    /// Estimated tokens the memory context of a turn may use.
    memory_tokens: usize,
    /// The dream this handle started. A dream belongs to the handle that
    /// dreams it: another one that takes a turn finds it lost and drops it.
    pub(crate) dream: Option<i64>,
    /// Where the lore lives; `None` leaves it out (see [`crate::lore`]).
    pub(crate) lore: Option<crate::Lore>,
    /// The model the vectors came from before [`Companion::reembed`] rebuilt
    /// them on this handle.
    rebuilt_from: Option<String>,
}

/// How the soul.md on disk relates to the one its memories were written under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonaStatus {
    /// First open: this persona is now the accepted one.
    New,
    Unchanged,
    /// The file changed. The front end must block chat until you choose to
    /// continue, update or fork.
    Changed {
        accepted_hash: String,
    },
}

impl Companion {
    pub fn open(data_dir: &Path, soul_path: &Path, deps: Deps) -> Result<Self> {
        Self::open_inner(data_dir, soul_path, deps, false)
    }

    /// The doctor's re-embed: opens the companion even though its vectors came
    /// from another embedding model, and rebuilds every vector with this one in
    /// a single transaction, so a failure leaves the old vectors in place.
    /// `progress` hears how many memories are embedded, of how many, and
    /// answers whether to go on: false stops it with [`Error::Cancelled`]
    /// before the vectors are swapped, so the old ones stay.
    pub fn reembed(
        data_dir: &Path,
        soul_path: &Path,
        deps: Deps,
        progress: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Self> {
        let mut companion = Self::open_inner(data_dir, soul_path, deps, true)?;
        companion.rebuilt_from = companion.stored_embedder()?;
        companion.rebuild_vectors(progress)?;
        Ok(companion)
    }

    /// Whether [`Companion::reembed`] moved the vectors to another model, so
    /// that a process still open on the old one must be restarted. False for a
    /// rebuild on the same model, and on a handle that rebuilt nothing.
    pub fn model_changed(&self) -> bool {
        self.rebuilt_from
            .as_deref()
            .is_some_and(|from| from != self.deps.embedder.model_id())
    }

    fn open_inner(data_dir: &Path, soul_path: &Path, deps: Deps, reembed: bool) -> Result<Self> {
        let soul = Soul::load(soul_path)?;
        let id = soul.traits.id;
        let db_path = data_dir.join(format!("{id}.db"));
        let key = deps.keys.key(id)?;
        let conn = db::open(&db_path, &key)?;
        let db_file = file_id(&db_path).map_err(|source| Error::Io {
            path: db_path.clone(),
            source,
        })?;
        let now = deps.clock.now_ms();

        match meta(&conn, "companion_id")? {
            None => set_meta(&conn, "companion_id", &id.to_string())?,
            Some(stored) if stored == id.to_string() => {}
            Some(stored) => {
                let stored = stored.parse().unwrap_or(Uuid::nil());
                return Err(Error::CompanionMismatch { stored, soul: id });
            }
        }

        if !reembed {
            ensure_vectors(&conn, deps.embedder.model_id(), deps.embedder.dimensions())?;
        }

        // One transaction: an accepted hash is never stored without its log line.
        let tx = conn.unchecked_transaction()?;
        let persona = match meta(&tx, "persona_hash")? {
            None => {
                set_meta(&tx, "persona_hash", &soul.hash)?;
                log(
                    &tx,
                    "cli",
                    "persona_accepted",
                    "persona",
                    None,
                    &json!({ "hash": soul.hash }),
                    now,
                )?;
                PersonaStatus::New
            }
            Some(hash) if hash == soul.hash => PersonaStatus::Unchanged,
            // The same file under the old whole-file hash: nothing changed, so
            // move the database to the body hash instead of asking.
            Some(hash) if hash == soul.legacy_hash => {
                set_meta(&tx, "persona_hash", &soul.hash)?;
                log(
                    &tx,
                    "cli",
                    "persona_rehashed",
                    "persona",
                    None,
                    &json!({ "hash": soul.hash }),
                    now,
                )?;
                PersonaStatus::Unchanged
            }
            Some(accepted_hash) => PersonaStatus::Changed { accepted_hash },
        };
        tx.commit()?;

        Ok(Self {
            conn,
            soul,
            soul_path: soul_path.to_owned(),
            db_path,
            db_file,
            deps,
            persona,
            ranking: Ranking::default(),
            duplicate_similarity: DUPLICATE_SIMILARITY,
            session_tokens: SESSION_TOKENS,
            memory_tokens: MEMORY_TOKENS,
            dream: None,
            lore: None,
            rebuilt_from: None,
        })
    }

    pub fn id(&self) -> Uuid {
        self.soul.traits.id
    }

    pub fn soul(&self) -> &Soul {
        &self.soul
    }

    /// The soul.md this handle was opened from.
    pub fn soul_path(&self) -> &Path {
        &self.soul_path
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// How this handle ranks recall on its own turns: the front end's setting,
    /// the defaults unless [`Companion::set_ranking`] changed it.
    pub fn ranking(&self) -> &Ranking {
        &self.ranking
    }

    /// Refuses a ranking recall can't work with (see [`Ranking::check`]).
    pub fn set_ranking(&mut self, ranking: Ranking) -> Result<()> {
        ranking.check()?;
        self.ranking = ranking;
        Ok(())
    }

    /// The cosine similarity from which a new memory counts as a copy of one
    /// of the same type; [`DUPLICATE_SIMILARITY`] unless set. It depends on the
    /// embedding model: another model spreads similar texts differently.
    /// Above 0 and at most 1: anything else would refuse every write or none.
    pub fn set_duplicate_similarity(&mut self, similarity: f32) -> Result<()> {
        if !(similarity > 0.0 && similarity <= 1.0) {
            return Err(Error::Invalid(format!(
                "duplicate_similarity is {similarity}; it must be above 0 and at most 1"
            )));
        }
        self.duplicate_similarity = similarity;
        Ok(())
    }

    /// The conversation's allowance: [`SESSION_TOKENS`] unless set.
    pub fn session_tokens(&self) -> usize {
        self.session_tokens
    }

    /// Sets the conversation's allowance, in estimated tokens. It is separate
    /// from the memory budget a turn is assembled in: tiredness, the end of a
    /// dream and how much of the night sleep reads are measured against it.
    pub fn set_session_tokens(&mut self, tokens: usize) -> Result<()> {
        if tokens == 0 {
            return Err(Error::Invalid(
                "session tokens is 0; a conversation needs some room".into(),
            ));
        }
        self.session_tokens = tokens;
        Ok(())
    }

    /// The memory budget a turn is assembled in: [`MEMORY_TOKENS`] unless set.
    pub fn memory_tokens(&self) -> usize {
        self.memory_tokens
    }

    /// Sets the memory budget, in estimated tokens: what the persona, the
    /// soul's sections, told facts, mood, the note, recalled memories and hot
    /// threads of one turn may use. The conversation has its own allowance.
    pub fn set_memory_tokens(&mut self, tokens: usize) -> Result<()> {
        if tokens == 0 {
            return Err(Error::Invalid(
                "memory tokens is 0; a turn needs room for its memory".into(),
            ));
        }
        self.memory_tokens = tokens;
        Ok(())
    }

    /// Writes a copy of the companion's whole database, as it is at this
    /// moment, to a new file under the same key. Safe while other processes
    /// write: the copy is one consistent snapshot. Refuses to overwrite a file.
    ///
    /// The companion isn't opened: a copy needs no embedding model, so one
    /// whose vectors came from another model, or whose persona changed, can
    /// still be moved.
    pub fn export(data_dir: &Path, soul: &Soul, key: &str, to: &Path) -> Result<()> {
        if to.exists() {
            return Err(Error::Invalid(format!("{} already exists", to.display())));
        }
        let target = to
            .to_str()
            .ok_or_else(|| Error::Invalid(format!("{} is not valid UTF-8", to.display())))?;
        let conn = db::open(&data_dir.join(format!("{}.db", soul.traits.id)), key)?;
        conn.execute("VACUUM INTO ?1", [target])?;
        Ok(())
    }

    pub fn deps(&self) -> &Deps {
        &self.deps
    }

    pub(crate) fn data_dir(&self) -> &Path {
        self.db_path.parent().expect("a database in a directory")
    }

    /// Takes a snapshot of this companion's database now.
    pub fn snapshot(&self, reason: Reason, keep: usize) -> Result<Option<Snapshot>> {
        let key = self.deps.keys.key(self.id())?;
        snapshot::take(
            self.data_dir(),
            self.id(),
            &key,
            reason,
            self.deps.clock.now_ms(),
            keep,
        )
    }

    /// What [`Companion::restore`] would do: the snapshot, and how many
    /// memories and turns were written since it was taken, and how many
    /// changes of any kind (edits, deletions, repairs) the write log holds
    /// since. All of them go. A read.
    pub fn restore_plan(&self, name: &str) -> Result<RestorePlan> {
        let snapshot = snapshot::find(self.data_dir(), self.id(), name)?;
        let since = |table: &str| -> Result<usize> {
            let n: i64 = self.conn.query_row(
                &format!("SELECT count(*) FROM {table} WHERE created_at > ?1"),
                [snapshot.taken_at],
                |r| r.get(0),
            )?;
            Ok(n as usize)
        };
        Ok(RestorePlan {
            memories: since("memories")?,
            turns: since("turns")?,
            writes: since("write_log")?,
            snapshot,
        })
    }

    /// Puts the database back as snapshot `name` holds it. Needs the freeze.
    ///
    /// The copy is checked first, as the companion would open it (the key,
    /// the ID, the schema, migrated when older), and marked frozen, with its
    /// log written into it and synced: a copy that fails any of it changes
    /// nothing. Then a snapshot of the present is taken, even with `keep` 0,
    /// so a restore can always be undone, and the copy replaces the file.
    /// Pruning waits until the swap is done. The restored companion stays
    /// frozen.
    ///
    /// The file is replaced, not written into: every handle on it, this one
    /// included, is refused with [`Error::DatabaseGone`] at its next
    /// [`Companion::refresh`] and must be opened again. A process still open
    /// on the old file closing later does not touch the new file's `-wal`
    /// and `-shm`: SQLite neither checkpoints nor deletes them when
    /// `databaseIsUnmoved` fails, as it does once the path names another file.
    ///
    /// Not closed: a process that opens the database between the removal of
    /// the old `-wal` and the rename, and then writes without a `refresh`,
    /// writes into a log beside the new file. No ordering of file operations
    /// closes that; the snapshot restored from and the one of the present
    /// both survive it.
    ///
    /// On Windows, which will not replace a file another process has open,
    /// it is refused with [`Error::InUse`] while any other handle is open on
    /// the database, and nothing is left behind: not the copy, not the
    /// snapshot of the present.
    pub fn restore(&mut self, name: &str, keep: usize) -> Result<Restored> {
        ensure_doctor(&self.conn)?;
        let id = self.id();
        let data_dir = self.data_dir().to_owned();
        let from = snapshot::find(&data_dir, id, name)?;
        let key = self.deps.keys.key(id)?;
        let part = self.db_path.with_extension("db.restoring");
        snapshot::remove_with_sidecars(&part);
        std::fs::copy(&from.path, &part).map_err(|source| Error::Io {
            path: from.path.clone(),
            source,
        })?;
        let now = self.deps.clock.now_ms();
        let prepared = prepare(&part, &key, id, &from.name, now)
            .and_then(|()| snapshot::take_unpruned(&data_dir, id, &key, Reason::Restore, now));
        let kept = match prepared {
            Ok(kept) => kept,
            Err(e) => {
                snapshot::remove_with_sidecars(&part);
                return Err(e);
            }
        };
        // This handle's connection goes first, so its close checkpoints and
        // removes its own -wal and -shm before the new file takes the name.
        self.conn = Connection::open_in_memory()?;
        if let Err(e) = swap(&part, &self.db_path) {
            snapshot::remove_with_sidecars(&part);
            // Refused before anything changed: the present is still in place,
            // so its copy would only pile up with each try.
            if matches!(e, Error::InUse(_)) {
                snapshot::remove_with_sidecars(&kept.path);
            }
            // Never a handle that passes `refresh` on an empty database.
            if let Ok(conn) = db::open(&self.db_path, &key) {
                self.conn = conn;
            }
            return Err(e);
        }
        // The swap is done: a failed prune only leaves one more snapshot.
        let _ = snapshot::prune(&data_dir, id, keep.max(1));
        Ok(Restored { from, kept })
    }

    /// Notes something this handle did, for diagnostics.
    pub fn diagnose(&self, event: &crate::diagnostics::Event) {
        self.deps.diagnostics.record(Some(self.id()), event);
    }

    pub fn persona_status(&self) -> &PersonaStatus {
        &self.persona
    }

    /// Takes up soul.md as it is on disk now, after this process wrote it:
    /// settings at once, and a new persona as a change still to settle
    /// ([`Companion::continue_with_persona`] or an update).
    pub fn reload_soul(&mut self) -> Result<()> {
        let soul = Soul::load(&self.soul_path)?;
        if soul.traits.id != self.id() {
            return Err(Error::CompanionMismatch {
                stored: self.id(),
                soul: soul.traits.id,
            });
        }
        let accepted = meta(&self.conn, "persona_hash")?;
        self.persona = match accepted {
            Some(hash) if hash != soul.hash => PersonaStatus::Changed {
                accepted_hash: hash,
            },
            _ => PersonaStatus::Unchanged,
        };
        self.soul = soul;
        Ok(())
    }

    /// "Continue" after a persona change: keep old memories as they were felt
    /// and write new ones under the new persona.
    pub fn continue_with_persona(&mut self) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        set_meta(&tx, "persona_hash", &self.soul.hash)?;
        let hash = json!({ "hash": self.soul.hash });
        log(
            &tx,
            "cli",
            "persona_continued",
            "persona",
            None,
            &hash,
            self.deps.clock.now_ms(),
        )?;
        tx.commit()?;
        self.persona = PersonaStatus::Unchanged;
        Ok(())
    }

    /// What a handle that stays open (a host plugin, `clanka chat`, MCP) does
    /// before each piece of work, to catch up with the disk.
    ///
    /// It refuses to go on when the database file was deleted or another took
    /// its place: SQLite keeps writing to a file that is gone, and nothing
    /// would ever read it again.
    ///
    /// It takes up the soul.md as it is on disk when the database has accepted
    /// its persona since this handle opened: `clanka soul continue` or
    /// `update` from another process settles an edit. Anything else is left
    /// for the persona check to refuse.
    pub fn refresh(&mut self) -> Result<()> {
        if file_id(&self.db_path).ok() != Some(self.db_file) {
            return Err(Error::DatabaseGone(self.db_path.clone()));
        }
        let accepted = meta(&self.conn, "persona_hash")?;
        if accepted.as_deref() == Some(self.soul.hash.as_str()) {
            // Another handle settled the edit this one opened on.
            if matches!(self.persona, PersonaStatus::Changed { .. }) {
                self.persona = PersonaStatus::Unchanged;
            }
            // The same persona with other settings, such as its lore grants:
            // taken up at once. A file caught mid-edit is read next time.
            if let Ok(soul) = Soul::load(&self.soul_path)
                && soul.traits.id == self.id()
                && soul.hash == self.soul.hash
            {
                self.soul = soul;
            }
            return Ok(());
        }
        let soul = Soul::load(&self.soul_path)?;
        if soul.traits.id == self.id() && accepted.as_deref() == Some(soul.hash.as_str()) {
            self.soul = soul;
            self.persona = PersonaStatus::Unchanged;
        }
        Ok(())
    }

    /// Whether the doctor has frozen writes. Read from the database each time,
    /// so a freeze from another process applies at once.
    pub fn is_frozen(&self) -> Result<bool> {
        Ok(meta(&self.conn, "frozen")?.as_deref() == Some("1"))
    }

    /// The model that made the stored vectors, read from the database: a
    /// re-embed from another process changes it under this handle.
    pub fn stored_embedder(&self) -> Result<Option<String>> {
        meta(&self.conn, "embedder_model")
    }

    /// The doctor's freeze. Freezing while out of character ([`crate::ooc`])
    /// keeps memory frozen when that ends; unfreezing ends it.
    pub fn set_frozen(&self, frozen: bool) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        set_meta(&tx, "frozen", if frozen { "1" } else { "0" })?;
        crate::ooc::doctor_froze(&tx, frozen, self.deps.clock.now_ms())?;
        let action = if frozen { "freeze" } else { "unfreeze" };
        log(
            &tx,
            "doctor",
            action,
            "companion",
            None,
            &json!({}),
            self.deps.clock.now_ms(),
        )?;
        Ok(tx.commit()?)
    }

    /// How big the database is on disk, and how much of that [`compact`]
    /// would give back.
    ///
    /// [`compact`]: Companion::compact
    pub fn storage(&self) -> Result<Storage> {
        // SQLCipher answers this one as text.
        let page: i64 = match self.conn.query_row("PRAGMA page_size", [], |r| {
            r.get::<_, rusqlite::types::Value>(0)
        })? {
            rusqlite::types::Value::Integer(n) => n,
            rusqlite::types::Value::Text(t) => t.parse().unwrap_or(0),
            _ => 0,
        };
        let free: i64 = self
            .conn
            .query_row("PRAGMA freelist_count", [], |r| r.get(0))?;
        let size = |path: &Path| std::fs::metadata(path).map_or(0, |m| m.len());
        let mut wal = self.db_path.clone().into_os_string();
        wal.push("-wal");
        Ok(Storage {
            file: size(&self.db_path),
            free: u64::try_from(page * free).unwrap_or(0),
            wal: size(Path::new(&wal)),
        })
    }

    /// Gives the database's free pages back to the disk and empties its
    /// write-ahead log as far as other processes' reads allow. Changes no
    /// row. Waits for, then fails on, a process that keeps writing.
    pub fn compact(&self) -> Result<Storage> {
        self.conn.execute_batch("VACUUM")?;
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        self.storage()
    }
}

/// A database's size on disk, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Storage {
    pub file: u64,
    /// Free pages inside the file, which [`Companion::compact`] gives back.
    pub free: u64,
    /// The write-ahead log beside it.
    pub wal: u64,
}

impl Companion {
    fn rebuild_vectors(&mut self, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<()> {
        // Embedding is slow, so it happens before the write lock is taken.
        let memories = interpretations(&self.conn)?;
        let embedder = &self.deps.embedder;
        let vectors = embed_all(embedder.as_ref(), &memories, progress)?;
        let mut ready: HashMap<i64, (String, Vec<u8>)> = memories
            .into_iter()
            .zip(vectors)
            .map(|((id, text), vector)| (id, (text, vector)))
            .collect();
        let (model, dimensions) = (embedder.model_id().to_owned(), embedder.dimensions());
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // Another process may have written or reworded a memory meanwhile:
        // whatever isn't in the first pass is embedded now, under the lock.
        let current = interpretations(&tx)?;
        let late: Vec<(i64, String)> = current
            .iter()
            .filter(|(id, text)| ready.get(id).is_none_or(|(embedded, _)| embedded != text))
            .cloned()
            .collect();
        for ((id, text), vector) in
            late.iter()
                .cloned()
                .zip(embed_all(embedder.as_ref(), &late, &mut |_, _| true)?)
        {
            ready.insert(id, (text, vector));
        }
        tx.execute_batch("DROP TABLE IF EXISTS memory_vectors")?;
        tx.execute("DELETE FROM meta WHERE key = 'embedder_model'", [])?;
        ensure_vectors(&tx, &model, dimensions)?;
        for (id, _) in &current {
            tx.execute(
                "INSERT INTO memory_vectors (memory_id, embedding) VALUES (?1, ?2)",
                params![id, ready[id].1],
            )?;
        }
        let summary = json!({ "model": model, "memories": current.len() });
        log(&tx, "doctor", "reembed", "companion", None, &summary, now)?;
        tx.commit()?;
        Ok(())
    }
}

fn interpretations(conn: &Connection) -> Result<Vec<(i64, String)>> {
    Ok(conn
        .prepare("SELECT id, interpretation FROM memories ORDER BY id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// One sqlite-vec blob per memory, in order, unless `progress` answers false.
fn embed_all(
    embedder: &dyn Embedder,
    memories: &[(i64, String)],
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Vec<Vec<u8>>> {
    let mut vectors = Vec::with_capacity(memories.len());
    for chunk in memories.chunks(64) {
        let texts: Vec<&str> = chunk.iter().map(|(_, t)| t.as_str()).collect();
        let embedded = embedder.embed(&texts)?;
        if embedded.len() != chunk.len() {
            return Err(Error::Embedder(format!(
                "expected {} vectors, got {}",
                chunk.len(),
                embedded.len()
            )));
        }
        for vector in &embedded {
            vectors.push(blob(vector, embedder.dimensions())?);
        }
        if !progress(vectors.len(), memories.len()) {
            return Err(Error::Cancelled);
        }
    }
    Ok(vectors)
}

/// A vector as sqlite-vec's little-endian f32 blob. Refuses one of the wrong
/// size, and one that is all zeros or not finite: its cosine similarity is
/// undefined, and a single such row makes every recall fail.
pub(crate) fn blob(vector: &[f32], dimensions: usize) -> Result<Vec<u8>> {
    if vector.len() != dimensions {
        return Err(Error::Embedder(format!(
            "expected a vector of {dimensions} dimensions, got {}",
            vector.len()
        )));
    }
    let norm: f32 = vector.iter().map(|x| x * x).sum();
    if !norm.is_finite() || norm == 0.0 {
        return Err(Error::Embedder(
            "the model returned a vector that is all zeros or not a number".into(),
        ));
    }
    Ok(vector.iter().flat_map(|x| x.to_le_bytes()).collect())
}

/// Checked inside every transaction that writes a vector: the doctor may have
/// re-embedded from another process after this handle embedded its text, and
/// a vector from the old model would sit among the new ones as noise.
pub(crate) fn ensure_embedder(conn: &Connection, model: &str) -> Result<()> {
    match meta(conn, "embedder_model")? {
        Some(stored) if stored != model => Err(Error::EmbedderChanged {
            stored,
            current: model.to_owned(),
        }),
        _ => Ok(()),
    }
}

/// Vectors are tied to the model that made them. A different model means the
/// doctor has to re-embed; searching old vectors with new queries is meaningless.
fn ensure_vectors(conn: &Connection, model: &str, dimensions: usize) -> Result<()> {
    match meta(conn, "embedder_model")? {
        Some(stored) if stored != model => {
            return Err(Error::EmbedderChanged {
                stored,
                current: model.to_owned(),
            });
        }
        Some(_) => {}
        None => {
            conn.execute_batch(&format!(
                "CREATE VIRTUAL TABLE IF NOT EXISTS memory_vectors USING vec0(\
                   memory_id INTEGER PRIMARY KEY, embedding float[{dimensions}] distance_metric=cosine)"
            ))?;
            set_meta(conn, "embedder_model", model)?;
        }
    }
    Ok(())
}

pub(crate) fn meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub(crate) fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Which file a path leads to: the same after a rename, another once the file
/// is deleted and made again.
type FileId = (u64, u64);

#[cfg(unix)]
fn file_id(path: &Path) -> std::io::Result<FileId> {
    use std::os::unix::fs::MetadataExt;
    let file = std::fs::metadata(path)?;
    Ok((file.dev(), file.ino()))
}

/// Off Unix, only whether the file is still there. That is enough on
/// Windows: while a handle has the database open, nothing can delete it or
/// rename another file over it, so the file it opened stays the one there.
#[cfg(not(unix))]
fn file_id(path: &Path) -> std::io::Result<FileId> {
    std::fs::metadata(path).map(|_| (0, 0))
}

/// Every write checks this inside its own transaction: the doctor's freeze and
/// the persona choice may come from another process at any moment.
pub(crate) fn ensure_writable(conn: &Connection, soul_hash: &str) -> Result<()> {
    if meta(conn, "archived")?.as_deref() == Some("1") {
        return Err(Error::Archived);
    }
    if meta(conn, "frozen")?.as_deref() == Some("1") {
        return Err(Error::Frozen);
    }
    if meta(conn, "persona_hash")?.as_deref() != Some(soul_hash) {
        return Err(Error::PersonaUnresolved);
    }
    Ok(())
}

/// [`ensure_writable`] for a write by `actor`, except that what the user
/// applies out of character writes only then, while everything else is frozen.
pub(crate) fn ensure_writable_by(
    conn: &Connection,
    soul_hash: &str,
    actor: crate::model::Actor,
) -> Result<()> {
    match actor {
        crate::model::Actor::Ooc => crate::ooc::ensure_ooc(conn, soul_hash),
        _ => ensure_writable(conn, soul_hash),
    }
}

/// The copy a restore puts in place, made ready beside the database: opened
/// as the companion would be, frozen, its restore logged, and all of that
/// written into the file itself and synced, so the -wal it leaves is empty.
fn prepare(part: &Path, key: &str, id: Uuid, from: &str, now: i64) -> Result<()> {
    let conn = db::open(part, key)?;
    match meta(&conn, "companion_id")? {
        Some(stored) if stored == id.to_string() => {}
        stored => {
            let stored = stored.and_then(|s| s.parse().ok()).unwrap_or(Uuid::nil());
            return Err(Error::CompanionMismatch { stored, soul: id });
        }
    }
    set_meta(&conn, "frozen", "1")?;
    log(
        &conn,
        "doctor",
        "restore",
        "companion",
        None,
        &json!({ "snapshot": from }),
        now,
    )?;
    let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    conn.close().map_err(|(_, e)| e)?;
    let wal = snapshot::sidecar(part, "-wal");
    let left = std::fs::metadata(&wal).map_or(0, |m| m.len());
    if busy != 0 || left > 0 {
        return Err(Error::Invalid(format!(
            "the copy's log was not written into {}; nothing was restored",
            part.display()
        )));
    }
    let io = |source| Error::Io {
        path: part.to_owned(),
        source,
    };
    // Opened for writing: Windows syncs only through a handle that can write.
    std::fs::OpenOptions::new()
        .write(true)
        .open(part)
        .and_then(|f| f.sync_all())
        .map_err(io)
}

/// Puts `part` in the database's place: the old `-wal` and `-shm` go first,
/// so they never meet the new file, then the rename, then the directory is
/// synced so the rename lasts.
///
/// On Windows a connection holds its `-wal` and `-shm` open without delete
/// sharing, so while another process has the database open the first
/// removal fails and nothing has changed.
fn swap(part: &Path, db_path: &Path) -> Result<()> {
    /// Windows's ERROR_SHARING_VIOLATION.
    const SHARING_VIOLATION: i32 = 32;
    for suffix in ["-wal", "-shm"] {
        let side = snapshot::sidecar(db_path, suffix);
        match std::fs::remove_file(&side) {
            Err(e) if cfg!(windows) && e.raw_os_error() == Some(SHARING_VIOLATION) => {
                return Err(Error::InUse(db_path.to_owned()));
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(Error::Io {
                    path: side,
                    source: e,
                });
            }
            _ => {}
        }
    }
    let io = |path: &Path| {
        let path = path.to_owned();
        move |source| Error::Io { path, source }
    };
    std::fs::rename(part, db_path).map_err(io(db_path))?;
    #[cfg(unix)]
    {
        let dir = db_path.parent().expect("a database in a directory");
        std::fs::File::open(dir)
            .and_then(|d| d.sync_all())
            .map_err(io(dir))?;
    }
    Ok(())
}

/// The doctor's gate: it writes only while everything else is frozen.
pub(crate) fn ensure_doctor(conn: &Connection) -> Result<()> {
    if meta(conn, "archived")?.as_deref() == Some("1") {
        return Err(Error::Archived);
    }
    if meta(conn, "frozen")?.as_deref() != Some("1") {
        return Err(Error::NotFrozen);
    }
    Ok(())
}

pub(crate) fn log(
    conn: &Connection,
    actor: &str,
    action: &str,
    target: &str,
    target_id: Option<i64>,
    payload: &Value,
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO write_log (actor, action, target, target_id, payload, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![actor, action, target, target_id, payload.to_string(), now],
    )?;
    Ok(())
}
