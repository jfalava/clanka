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

-- The actor `ooc` and the version reason `ooc`, for what the user applied out
-- of character. SQLite can't widen a CHECK, so both tables are rebuilt as they
-- were with the one word more. Nothing references either.
CREATE TABLE write_log_new (
  id INTEGER PRIMARY KEY,
  actor TEXT NOT NULL CHECK (actor IN ('writer', 'sleep', 'doctor', 'cli', 'ooc')),
  action TEXT NOT NULL,
  target TEXT NOT NULL,
  target_id INTEGER,
  payload TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(payload)),
  created_at INTEGER NOT NULL
) STRICT;
INSERT INTO write_log_new (id, actor, action, target, target_id, payload, created_at)
SELECT id, actor, action, target, target_id, payload, created_at FROM write_log;
DROP TABLE write_log;
ALTER TABLE write_log_new RENAME TO write_log;

CREATE TABLE memory_versions_new (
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
INSERT INTO memory_versions_new
  (id, memory_id, interpretation, level, persona_hash, reason, drift_event_id, created_at)
SELECT id, memory_id, interpretation, level, persona_hash, reason, drift_event_id, created_at
FROM memory_versions;
DROP TABLE memory_versions;
ALTER TABLE memory_versions_new RENAME TO memory_versions;
