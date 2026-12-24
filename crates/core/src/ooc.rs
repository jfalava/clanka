//! Out of character: while the user questions the model that plays the
//! companion in one Hermes chat (`/ooc`), memory is frozen and every other
//! front end is refused. `cli/core/ooc.blood` runs it; the engine only has to
//! see that it goes on.

use crate::{Companion, Result};
use rusqlite::{Connection, params};

/// Marks a freeze from the doctor while out of character, or ends the
/// stretch when the doctor unfreezes: [`Companion::set_frozen`] in `tx`.
pub(crate) fn doctor_froze(conn: &Connection, frozen: bool, now: i64) -> Result<()> {
    if frozen {
        conn.execute(
            "UPDATE ooc_sessions SET doctor_frozen = 1 WHERE ended_at IS NULL",
            [],
        )?;
    } else {
        conn.execute(
            "UPDATE ooc_sessions SET ended_at = ?1, ended_by = 'unfreeze' WHERE ended_at IS NULL",
            [now],
        )?;
    }
    Ok(())
}

impl Companion {
    /// Whether a chat is out of character. Read from the database each time:
    /// it starts and ends in another process.
    pub fn out_of_character(&self) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM ooc_sessions WHERE ended_at IS NULL)",
            [],
            |r| r.get(0),
        )?)
    }

    /// How long memory was out of character between `since` and `now`, in ms:
    /// time away doesn't count it, since nobody was away.
    pub(crate) fn ooc_time_since(&self, since: i64, now: i64) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT coalesce(sum(max(0, coalesce(ended_at, ?2) - max(started_at, ?1))), 0)
             FROM ooc_sessions WHERE coalesce(ended_at, ?2) > ?1",
            params![since, now],
            |r| r.get(0),
        )?)
    }
}
