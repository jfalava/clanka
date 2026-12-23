-- One database per companion. Rules that must hold for every process that
-- opens the file live here as constraints and triggers, not only in the code.

CREATE TABLE meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;

CREATE TABLE sessions (
  id INTEGER PRIMARY KEY,
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  -- 'sleep', or 'doctor' when the doctor closed it.
  ended_by TEXT CHECK (ended_by IN ('sleep', 'doctor')),
  -- A dream: a session the user narrates and the companion lives through, then
  -- wakes from. One that woke ended by 'sleep' (the wake pass); one its front
  -- end lost was dropped, and has an ended_at but no ended_by.
  dream INTEGER NOT NULL DEFAULT 0 CHECK (dream IN (0, 1)),
  -- A night ends when the goodnight reply is recorded, and sleep (or waking,
  -- for a dream) consolidates it behind, so nobody waits for the model. A
  -- session ended by 'sleep' with no consolidated_at still waits for that pass.
  consolidated_at INTEGER,
  -- Passes over it that failed on the model's side; past a few it is left.
  consolidation_attempts INTEGER NOT NULL DEFAULT 0
) STRICT;

-- The immutable transcript: the truth. Only a CLI hard delete removes rows.
CREATE TABLE turns (
  id INTEGER PRIMARY KEY,
  session_id INTEGER NOT NULL REFERENCES sessions(id),
  role TEXT NOT NULL CHECK (role IN ('user', 'companion')),
  content TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  -- A dream message marked as an echo: a scene from the past. A fact survives
  -- a dream only if an echo showed it.
  echo INTEGER NOT NULL DEFAULT 0 CHECK (echo IN (0, 1))
) STRICT;

CREATE TRIGGER turns_immutable BEFORE UPDATE ON turns
BEGIN
  SELECT RAISE(ABORT, 'turns are immutable');
END;

-- The companion's interpretation of the transcript.
CREATE TABLE memories (
  id INTEGER PRIMARY KEY,
  type TEXT NOT NULL CHECK (type IN (
    'user_fact', 'preference', 'episode', 'relationship',
    'promise', 'opinion', 'open_thread', 'persona_note')),
  level TEXT NOT NULL CHECK (level IN ('faint', 'normal', 'vivid', 'seared')),
  -- JSON object of checkable facts (names, dates, places). Immutable.
  facts TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(facts) AND json_type(facts) = 'object'),
  interpretation TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'superseded')),
  superseded_by INTEGER REFERENCES memories(id),
  occurred_at INTEGER,
  persona_hash TEXT NOT NULL,
  -- Opinions: how strongly the companion holds the stance (0–1).
  strength REAL CHECK (strength IS NULL OR strength BETWEEN 0 AND 1),
  -- Open threads.
  urgency TEXT CHECK (urgency IN ('simmering', 'hot')),
  resolved_at INTEGER,
  recall_count INTEGER NOT NULL DEFAULT 0,
  last_recalled_session INTEGER REFERENCES sessions(id),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  -- How the memory feels to the companion, −1 to 1. Drives mood-congruent
  -- recall: a sad mood surfaces sad memories first. NULL means neutral or
  -- unknown.
  valence REAL CHECK (valence IS NULL OR valence BETWEEN -1 AND 1),
  -- Made in a dream: a fragment (faint, no facts, recalled only in later
  -- dreams) or the one thing an echo seared in, recalled awake as learned in a
  -- dream.
  dreamt INTEGER NOT NULL DEFAULT 0
    CHECK (dreamt IN (0, 1) AND (dreamt = 0 OR level = 'seared' OR (level = 'faint' AND facts = '{}'))),
  CHECK ((type = 'opinion') = (strength IS NOT NULL)),
  CHECK ((type = 'open_thread') = (urgency IS NOT NULL)),
  CHECK ((status = 'superseded') = (superseded_by IS NOT NULL))
) STRICT;

CREATE INDEX memories_active ON memories(status, type);

CREATE TRIGGER memories_facts_immutable BEFORE UPDATE OF facts ON memories
WHEN NEW.facts IS NOT OLD.facts
BEGIN
  SELECT RAISE(ABORT, 'facts are immutable; supersede the memory instead');
END;

CREATE TRIGGER memories_seared_frozen BEFORE UPDATE OF interpretation, level ON memories
WHEN OLD.level = 'seared'
  AND (NEW.interpretation IS NOT OLD.interpretation OR NEW.level IS NOT OLD.level)
BEGIN
  SELECT RAISE(ABORT, 'seared memories never change');
END;

-- Every change to a memory, including drift, as a new row.
CREATE TABLE memory_versions (
  id INTEGER PRIMARY KEY,
  memory_id INTEGER NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
  interpretation TEXT NOT NULL,
  level TEXT NOT NULL,
  persona_hash TEXT NOT NULL,
  reason TEXT NOT NULL CHECK (reason IN (
    'written', 'drift', 'escalated', 'reinterpreted', 'cli', 'rollback', 'ooc')),
  drift_event_id INTEGER REFERENCES drift_events(id),
  created_at INTEGER NOT NULL
) STRICT;

-- Turns that anchor a memory's facts.
CREATE TABLE memory_sources (
  memory_id INTEGER NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
  turn_id INTEGER NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
  PRIMARY KEY (memory_id, turn_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE drift_events (
  id INTEGER PRIMARY KEY,
  session_id INTEGER NOT NULL REFERENCES sessions(id),
  memory_id INTEGER NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
  -- Stored as text: SQLite integers are signed 64-bit.
  seed TEXT NOT NULL,
  magnitude REAL NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

-- Editable soul sections (about you, the relationship). The persona is a file.
CREATE TABLE soul_section_versions (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  content TEXT NOT NULL,
  persona_hash TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX soul_section_versions_name ON soul_section_versions(name, id);

CREATE TABLE mood_states (
  id INTEGER PRIMARY KEY,
  session_id INTEGER REFERENCES sessions(id),
  valence REAL NOT NULL CHECK (valence BETWEEN -1 AND 1),
  energy REAL NOT NULL CHECK (energy BETWEEN -1 AND 1),
  warmth REAL NOT NULL CHECK (warmth BETWEEN -1 AND 1),
  cause TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE turn_notes (
  id INTEGER PRIMARY KEY,
  turn_id INTEGER NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
  note TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

-- Every write, for the doctor's "show writes since" and rollback. `ooc` is what
-- the user applied out of character.
CREATE TABLE write_log (
  id INTEGER PRIMARY KEY,
  actor TEXT NOT NULL CHECK (actor IN ('writer', 'sleep', 'doctor', 'cli', 'ooc')),
  action TEXT NOT NULL,
  target TEXT NOT NULL,
  target_id INTEGER,
  payload TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(payload)),
  created_at INTEGER NOT NULL
) STRICT;

CREATE VIRTUAL TABLE memories_fts
USING fts5(interpretation, facts, content='memories', content_rowid='id');

CREATE TRIGGER memories_fts_ai AFTER INSERT ON memories BEGIN
  INSERT INTO memories_fts(rowid, interpretation, facts)
  VALUES (NEW.id, NEW.interpretation, NEW.facts);
END;

CREATE TRIGGER memories_fts_ad AFTER DELETE ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, interpretation, facts)
  VALUES ('delete', OLD.id, OLD.interpretation, OLD.facts);
END;

CREATE TRIGGER memories_fts_au AFTER UPDATE OF interpretation, facts ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, interpretation, facts)
  VALUES ('delete', OLD.id, OLD.interpretation, OLD.facts);
  INSERT INTO memories_fts(rowid, interpretation, facts)
  VALUES (NEW.id, NEW.interpretation, NEW.facts);
END;

-- One vector per memory, little-endian f32s, all from the model that meta's
-- embedder_model names. A search reads every one.
CREATE TABLE memory_vectors (
  memory_id INTEGER PRIMARY KEY REFERENCES memories(id) ON DELETE CASCADE,
  embedding BLOB NOT NULL
) STRICT;

-- Each time the companion pushed back on the user, for the rolling pushback budget. Clashes
-- with a core value are recorded too but never count against the budget.
CREATE TABLE pushbacks (
  id INTEGER PRIMARY KEY,
  turn_id INTEGER NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
  core_value INTEGER NOT NULL CHECK (core_value IN (0, 1)),
  about TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX pushbacks_turn ON pushbacks(turn_id);

-- Which exchanges the writer has reflected on, so one whose reflection failed
-- (the model was down, the process exited) is caught up on with a later one
-- instead of being lost. Turns are immutable, so the mark is its own table.
CREATE TABLE reflections (
  companion_turn_id INTEGER PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE,
  user_turn_id INTEGER NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
  -- 'running' is a claim: no other handle reflects on the exchange meanwhile.
  state TEXT NOT NULL CHECK (state IN ('running', 'done', 'failed')),
  attempts INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  -- Tries that didn't count against an exchange because the model couldn't be
  -- reached or memory was frozen. Counted so an outage that never ends, or a
  -- model that fails the same way every time, stops being retried.
  refunded INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX reflections_user_turn ON reflections(user_turn_id);

-- Every reflection looks for the ones still owed, which are few; without this
-- it read the mark of every exchange ever had.
CREATE INDEX reflections_owed ON reflections(companion_turn_id) WHERE state != 'done';

-- Lore: shared world reference that lives in files outside the database
-- (crate::lore). What is the companion's own about it lives here.

-- What the companion knows about an entry, private unless `released_line`
-- names the ledger line that published it. Deleted only by
-- `clanka lore forget`.
CREATE TABLE lore_notes (
  id INTEGER PRIMARY KEY,
  entry TEXT NOT NULL,
  text TEXT NOT NULL,
  provenance TEXT NOT NULL CHECK (provenance IN ('told', 'worked_out', 'dreamt')),
  session_id INTEGER REFERENCES sessions(id),
  released_line TEXT,
  created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX lore_notes_entry ON lore_notes(entry, id);

-- Entries open in a session, read most recently last. `shown` is the hash of
-- the entry as last shown to the model, so a host that replays its history
-- isn't sent the same text again.
CREATE TABLE lore_open (
  session_id INTEGER NOT NULL REFERENCES sessions(id),
  entry TEXT NOT NULL,
  read_at INTEGER NOT NULL,
  shown TEXT,
  PRIMARY KEY (session_id, entry)
) STRICT;

-- Read receipts: the hash of the entry's text and the newest ledger line as
-- last read.
CREATE TABLE lore_reads (
  entry TEXT PRIMARY KEY,
  text_hash TEXT NOT NULL,
  last_line TEXT,
  read_at INTEGER NOT NULL
) STRICT;

-- Entries the companion may read without a grant in its soul: one an entry
-- it read `opens`, or a stub it made.
CREATE TABLE lore_earned (
  entry TEXT PRIMARY KEY,
  via TEXT NOT NULL,
  earned_at INTEGER NOT NULL
) STRICT;

-- Ledger lines the companion wrote, kept until they are appended to the
-- entry's ledger file, so a lock timeout or a crash only delays them.
CREATE TABLE lore_outbox (
  id INTEGER PRIMARY KEY,
  entry TEXT NOT NULL,
  kind TEXT NOT NULL,
  line TEXT NOT NULL CHECK (json_valid(line)),
  session_id INTEGER REFERENCES sessions(id),
  created_at INTEGER NOT NULL,
  flushed_at INTEGER
) STRICT;

CREATE INDEX lore_outbox_unflushed ON lore_outbox(flushed_at, id);
CREATE INDEX lore_outbox_session ON lore_outbox(session_id, kind);

-- Out of character (crate::ooc): the user stops the roleplay in one host chat
-- to question the model that plays the companion. Memory is frozen meanwhile,
-- and only what the user applies from that chat writes, as the actor `ooc`.

-- One stretch out of character, in the host chat `chat`. Open while ended_at
-- is NULL; the core keeps it to one at a time. A chat whose stretch ended is
-- spent: it never goes back to roleplay.
CREATE TABLE ooc_sessions (
  id INTEGER PRIMARY KEY,
  chat TEXT NOT NULL,
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  ended_by TEXT CHECK (ended_by IN ('resume', 'sleep', 'discard', 'unfreeze')),
  -- Messages the model answered as itself: the first gets the whole framing.
  turns INTEGER NOT NULL DEFAULT 0,
  -- Memory was frozen by the doctor as well (before or during): leaving
  -- leaves that freeze on.
  doctor_frozen INTEGER NOT NULL DEFAULT 0 CHECK (doctor_frozen IN (0, 1)),
  CHECK ((ended_at IS NULL) = (ended_by IS NULL))
) STRICT;

CREATE INDEX ooc_sessions_chat ON ooc_sessions(chat);

-- Turns a rewind took out of the conversation. The transcript keeps them, but
-- nothing reads them as said: not the context, reflection, sleep or a dream's
-- waking. Only the model out of character does, as evidence.
CREATE TABLE hidden_turns (
  turn_id INTEGER PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE,
  ooc_id INTEGER NOT NULL REFERENCES ooc_sessions(id),
  created_at INTEGER NOT NULL
) STRICT;

-- The transcript as said: every turn a rewind didn't hide.
CREATE VIEW kept_turns AS
SELECT * FROM turns WHERE id NOT IN (SELECT turn_id FROM hidden_turns);

-- What the model proposed out of character. Nothing in it applies itself:
-- only the user's own command does, and marks it applied.
CREATE TABLE ooc_proposals (
  id INTEGER PRIMARY KEY,
  ooc_id INTEGER NOT NULL REFERENCES ooc_sessions(id),
  kind TEXT NOT NULL CHECK (kind IN (
    'append_memory', 'rewrite_memory', 'delete_memory', 'resolve_thread',
    'reopen_thread', 'section', 'soul_body', 'trait')),
  payload TEXT NOT NULL CHECK (json_valid(payload) AND json_type(payload) = 'object'),
  reason TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  applied_at INTEGER
) STRICT;
