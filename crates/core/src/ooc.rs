//! Out of character: the user stops the roleplay in one host chat (`/ooc` on
//! Hermes) to question the model that plays the companion, with the evidence
//! of what it was given, and to fix what went wrong.
//!
//! While out of character the doctor's freeze is on, so nothing else writes,
//! and the chat it happens in is recorded: its messages go to the model as
//! itself, every other chat and front end is refused, and once it ends that
//! chat never goes back to roleplay. The model only reads and proposes. What
//! changes memory is the user's own command applying a proposal, written as
//! the actor `ooc` and only while out of character, or a rewind, which hides
//! the last exchanges from the conversation and rolls back what they wrote.
//! The transcript keeps hidden turns; nothing reads them as said.

use crate::companion::{log, meta, set_meta};
use crate::doctor::Rollback;
use crate::memory::{MemoryDraft, Rewrite, rewrite_interpretation};
use crate::model::{Actor, Level, MemoryType, Section, SessionEnd, Speaker, Urgency};
use crate::{Companion, Error, Result};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// A stretch out of character, open in host chat `chat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutOfCharacter {
    pub id: i64,
    /// The host's own name for the chat, as the host gave it.
    pub chat: String,
    pub started_at: i64,
    /// Messages the model has answered as itself so far.
    pub turns: i64,
    /// The doctor froze memory as well: leaving leaves that freeze on.
    pub doctor_frozen: bool,
}

/// How a stretch out of character ends, as the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    /// Memory unfreezes and the conversation goes on, in a new chat.
    Resume,
    /// Memory unfreezes and the companion sleeps on the conversation, or
    /// wakes from its dream. The host ends the night itself.
    Sleep,
    /// The conversation was rewound to its start and ended with no night.
    Discard,
}

impl Leaving {
    pub fn as_str(self) -> &'static str {
        match self {
            Leaving::Resume => "resume",
            Leaving::Sleep => "sleep",
            Leaving::Discard => "discard",
        }
    }
}

/// The gate for what the user applies out of character: memory frozen, the
/// stretch open, the persona settled.
pub(crate) fn ensure_ooc(conn: &Connection, soul_hash: &str) -> Result<()> {
    if meta(conn, "archived")?.as_deref() == Some("1") {
        return Err(Error::Archived);
    }
    if meta(conn, "frozen")?.as_deref() != Some("1") || open(conn)?.is_none() {
        return Err(Error::NotOutOfCharacter);
    }
    if meta(conn, "persona_hash")?.as_deref() != Some(soul_hash) {
        return Err(Error::PersonaUnresolved);
    }
    Ok(())
}

fn open(conn: &Connection) -> Result<Option<OutOfCharacter>> {
    Ok(conn
        .query_row(
            "SELECT id, chat, started_at, turns, doctor_frozen FROM ooc_sessions
             WHERE ended_at IS NULL ORDER BY id DESC LIMIT 1",
            [],
            |r| {
                Ok(OutOfCharacter {
                    id: r.get(0)?,
                    chat: r.get(1)?,
                    started_at: r.get(2)?,
                    turns: r.get(3)?,
                    doctor_frozen: r.get(4)?,
                })
            },
        )
        .optional()?)
}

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
    /// The stretch out of character going on, if one is. Read from the
    /// database each time: it starts and ends in another process.
    pub fn out_of_character(&self) -> Result<Option<OutOfCharacter>> {
        open(&self.conn)
    }

    /// Whether host chat `chat` was out of character and the stretch ended:
    /// its history holds the model talking as itself, so it never goes back
    /// to roleplay.
    pub fn ooc_spent(&self, chat: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM ooc_sessions WHERE chat = ?1 AND ended_at IS NOT NULL LIMIT 1",
                [chat],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Stops the roleplay in host chat `chat`: memory freezes, and the chat
    /// is the one the model talks in as itself. Again in the same chat it
    /// changes nothing. Refused while another chat is out of character, and
    /// in a chat whose stretch ended. A freeze that was on already (the
    /// doctor's) stays on when the stretch ends.
    pub fn enter_ooc(&mut self, chat: &str) -> Result<OutOfCharacter> {
        if chat.trim().is_empty() {
            return Err(Error::Invalid(
                "the chat has no name to be told apart by".into(),
            ));
        }
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if meta(&tx, "archived")?.as_deref() == Some("1") {
            return Err(Error::Archived);
        }
        if let Some(open) = open(&tx)? {
            if open.chat == chat {
                return Ok(open);
            }
            return Err(Error::Invalid(
                "another chat is out of character already: `/ooc resume` there, or \
                 `clanka doctor unfreeze`"
                    .into(),
            ));
        }
        let spent = tx
            .query_row(
                "SELECT 1 FROM ooc_sessions WHERE chat = ?1 LIMIT 1",
                [chat],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if spent {
            return Err(Error::Invalid(
                "this chat was out of character already; start a new chat".into(),
            ));
        }
        let frozen = meta(&tx, "frozen")?.as_deref() == Some("1");
        tx.execute(
            "INSERT INTO ooc_sessions (chat, started_at, doctor_frozen) VALUES (?1, ?2, ?3)",
            params![chat, now, frozen],
        )?;
        set_meta(&tx, "frozen", "1")?;
        log(&tx, "ooc", "enter", "companion", None, &json!({}), now)?;
        let open = open(&tx)?.expect("just opened");
        tx.commit()?;
        Ok(open)
    }

    /// Ends the stretch out of character: memory unfreezes, unless the
    /// doctor froze it too. Returns whether memory is still frozen.
    pub fn leave_ooc(&mut self, how: Leaving) -> Result<bool> {
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let open = open(&tx)?.ok_or(Error::NotOutOfCharacter)?;
        tx.execute(
            "UPDATE ooc_sessions SET ended_at = ?1, ended_by = ?2 WHERE id = ?3",
            params![now, how.as_str(), open.id],
        )?;
        if !open.doctor_frozen {
            set_meta(&tx, "frozen", "0")?;
        }
        log(
            &tx,
            "ooc",
            "leave",
            "companion",
            None,
            &json!({ "how": how.as_str(), "turns": open.turns }),
            now,
        )?;
        tx.commit()?;
        Ok(open.doctor_frozen)
    }

    /// Counts a message the model answers as itself. Returns whether it is
    /// the stretch's first, which gets the whole framing ([`framing`]).
    pub fn ooc_turn(&mut self) -> Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let open = open(&tx)?.ok_or(Error::NotOutOfCharacter)?;
        tx.execute(
            "UPDATE ooc_sessions SET turns = turns + 1 WHERE id = ?1",
            [open.id],
        )?;
        tx.commit()?;
        Ok(open.turns == 0)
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

    /// Whether the conversation going on was resumed from out of character
    /// and nothing was said in it since: its next message comes from a new
    /// host chat, which has none of the conversation in its history.
    pub fn resumed_conversation(&self) -> Result<bool> {
        let Some(session) = self.conversation()? else {
            return Ok(false);
        };
        let resumed: Option<i64> = self
            .conn
            .query_row(
                "SELECT o.ended_at FROM ooc_sessions o
                 WHERE o.id = (SELECT max(id) FROM ooc_sessions WHERE ended_at IS NOT NULL)
                   AND o.ended_by IN ('resume', 'unfreeze')
                   AND o.ended_at >= (SELECT max(created_at) FROM kept_turns WHERE session_id = ?1)",
                [session],
                |r| r.get(0),
            )
            .optional()?;
        Ok(resumed.is_some())
    }

    /// The conversation going on: the dream, or the waking session with
    /// something said in it.
    pub(crate) fn conversation(&self) -> Result<Option<i64>> {
        match self.dreaming()? {
            Some(dream) => Ok(Some(dream)),
            None => self.session_in_progress(),
        }
    }

    /// The conversation going on, exchange by exchange, oldest first, as it
    /// stands: turns a rewind hid are left out. Empty when none is going on.
    pub fn exchanges(&self) -> Result<Vec<Exchange>> {
        let Some(session) = self.conversation()? else {
            return Ok(Vec::new());
        };
        let rows: Vec<(i64, Speaker, String, i64)> = self
            .conn
            .prepare(
                "SELECT id, role, content, created_at FROM kept_turns
                 WHERE session_id = ?1 ORDER BY id",
            )?
            .query_map([session], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut out: Vec<Exchange> = Vec::new();
        let mut last = None;
        for (id, role, content, at) in rows {
            // Messages of the user's that got no reply belong to the next one.
            if out.is_empty() || (role == Speaker::User && last == Some(Speaker::Companion)) {
                out.push(Exchange {
                    turns: Vec::new(),
                    said: preview(&content),
                    at,
                });
            }
            out.last_mut().expect("pushed").turns.push(id);
            last = Some(role);
        }
        Ok(out)
    }

    /// What [`Companion::rewind`] of the last `n` exchanges would do. A read.
    ///
    /// Everything logged after the point is rolled back, as `clanka doctor
    /// rollback` does. The point is when the first of them was said, or
    /// later when a write from before them landed after: the reflection on
    /// the exchange before, or the last night's sleep, both of which run
    /// behind the conversation.
    pub fn rewind_plan(&self, n: usize) -> Result<Rewind> {
        let all = self.exchanges()?;
        if n == 0 || n > all.len() {
            return Err(Error::Invalid(match all.len() {
                0 => "no conversation is going on, so there is nothing to rewind".into(),
                1 => "the conversation has 1 exchange to rewind".into(),
                len => format!("the conversation has {len} exchanges; rewind 1 to {len} of them"),
            }));
        }
        let cut = all.len() - n;
        let mut to = all[cut].at - 1;
        if let Some(reply) = cut.checked_sub(1).and_then(|i| all[i].turns.last()) {
            let reflected: Option<i64> = self
                .conn
                .query_row(
                    "SELECT updated_at FROM reflections WHERE companion_turn_id = ?1",
                    [reply],
                    |r| r.get(0),
                )
                .optional()?;
            to = to.max(reflected.unwrap_or(to));
        }
        let slept: Option<i64> =
            self.conn
                .query_row("SELECT max(consolidated_at) FROM sessions", [], |r| {
                    r.get(0)
                })?;
        to = to.max(slept.unwrap_or(to));
        Ok(Rewind {
            exchanges: all[cut..].to_vec(),
            to,
            rollback: self.rollback_plan(to)?,
            blocking: self.ooc_edits_since(to)?,
        })
    }

    /// Edits applied out of character after `to`: a rollback to `to` would
    /// undo them without a word, so a rewind past them is refused.
    fn ooc_edits_since(&self, to: i64) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT count(*) FROM write_log
             WHERE actor = 'ooc' AND target IN ('memory', 'soul_section') AND created_at > ?1",
            [to],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    /// Takes the last `n` exchanges out of the conversation: their turns are
    /// hidden, and everything written after the point [`rewind_plan`] names
    /// is rolled back. Reflections on earlier exchanges that the rollback
    /// undid are tried again later. Only out of character, and refused when
    /// an edit applied out of character comes after the point.
    ///
    /// [`rewind_plan`]: Companion::rewind_plan
    pub fn rewind(&mut self, n: usize) -> Result<Rewind> {
        ensure_ooc(&self.conn, &self.soul.hash)?;
        let mut plan = self.rewind_plan(n)?;
        if plan.blocking > 0 {
            return Err(Error::Invalid(
                "an edit applied out of character was written after that point, and the \
                 rollback would undo it. Rewind first, then apply"
                    .into(),
            ));
        }
        let ooc = self.out_of_character()?.ok_or(Error::NotOutOfCharacter)?.id;
        let turns: Vec<i64> = plan
            .exchanges
            .iter()
            .flat_map(|e| e.turns.clone())
            .collect();
        let to = plan.to;
        plan.rollback = self.rollback_and(to, &|tx, now| {
            for turn in &turns {
                tx.execute(
                    "INSERT INTO hidden_turns (turn_id, ooc_id, created_at) VALUES (?1, ?2, ?3)",
                    params![turn, ooc, now],
                )?;
            }
            tx.execute(
                "UPDATE reflections SET state = 'failed', attempts = 0
                 WHERE state = 'done' AND updated_at > ?1
                   AND companion_turn_id NOT IN (SELECT turn_id FROM hidden_turns)",
                [to],
            )?;
            log(
                tx,
                "ooc",
                "rewind",
                "companion",
                None,
                &json!({ "exchanges": n, "turns": turns.len(), "to": to }),
                now,
            )
        })?;
        Ok(plan)
    }

    /// What [`Companion::discard`] would do: rewind every exchange of the
    /// conversation going on. A read.
    pub fn discard_plan(&self) -> Result<Rewind> {
        match self.exchanges()?.len() {
            0 => Ok(Rewind {
                exchanges: Vec::new(),
                to: self.deps.clock.now_ms(),
                rollback: Rollback::default(),
                blocking: 0,
            }),
            n => self.rewind_plan(n),
        }
    }

    /// Rewinds the conversation going on to its start and ends it with no
    /// night (a dream is dropped), then ends the stretch out of character.
    pub fn discard(&mut self) -> Result<Rewind> {
        ensure_ooc(&self.conn, &self.soul.hash)?;
        let n = self.exchanges()?.len();
        let report = if n == 0 {
            self.discard_plan()?
        } else {
            self.rewind(n)?
        };
        if self.drop_dream()?.is_none() {
            let open: Option<i64> = self
                .conn
                .query_row(
                    "SELECT s.id FROM sessions s WHERE s.ended_at IS NULL
                     AND EXISTS (SELECT 1 FROM turns WHERE session_id = s.id)
                     ORDER BY s.id DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(session) = open {
                self.end_session(session, SessionEnd::Doctor)?;
            }
        }
        self.leave_ooc(Leaving::Discard)?;
        Ok(report)
    }
}

/// One exchange of a conversation: what the user said, every message of
/// theirs until a reply, and what the companion replied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Exchange {
    /// Its turns in order, the user's first.
    pub turns: Vec<i64>,
    /// The first words of what the user said, to tell it apart.
    pub said: String,
    pub at: i64,
}

/// What a rewind does, or did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rewind {
    /// The exchanges taken out, oldest first.
    pub exchanges: Vec<Exchange>,
    /// Everything logged after this point is rolled back.
    pub to: i64,
    pub rollback: Rollback,
    /// Edits applied out of character after the point, which refuse it.
    pub blocking: usize,
}

/// The first words of a message, as the companion heard it.
fn preview(text: &str) -> String {
    const WORDS: usize = 8;
    let heard = crate::memory::heard(text);
    let words: Vec<&str> = heard.split_whitespace().collect();
    if words.len() > WORDS {
        format!("{}…", words[..WORDS].join(" "))
    } else {
        words.join(" ")
    }
}

/// The traits a proposal may move: the ones that set how the companion
/// behaves. Its name and ID, the doctor token, its lore and its dreams are
/// the user's alone.
pub const TUNABLE: [&str; 8] = [
    "contrariness",
    "persistence",
    "time_sense",
    "recall_window",
    "drift",
    "tired_at",
    "sleep_at",
    "pushback_window",
];

/// What each trait a proposal may move does, for the model out of
/// character, which never sees the values.
pub const TRAITS: &str = "\
- contrariness (0 to 1): how often it pushes back; 0.5 argues sometimes, 0.8 is a handful.
- persistence (0 to 1): 0 forgets and forgives; 1 chases unresolved things hardest and longest.
- time_sense (on or off): time away shifts its warmth, warmer after a good parting, cooler after a bad one.
- recall_window (1 to 5): how many of the user's recent messages are used to search memory.
- drift (0 to 1): how much memories blur while it sleeps; 0 is a tape recorder.
- tired_at and sleep_at (0 to 1, tired_at below sleep_at): how much of the conversation's room it fills before it gets tired, then asks to sleep.
- pushback_window (turns): how many turns its pushback budget is counted over.";

/// A change the model proposes. Nothing applies it but the user's command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// A new memory. Its facts must be said word for word in the turns it
    /// cites, hidden ones included; one that cites none has no facts.
    AppendMemory {
        #[serde(rename = "type")]
        kind: String,
        level: String,
        interpretation: String,
        #[serde(default, skip_serializing_if = "Map::is_empty")]
        facts: Map<String, Value>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cites: Vec<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        strength: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        urgency: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        valence: Option<f64>,
    },
    /// A new text or level for a memory that isn't seared.
    RewriteMemory {
        memory: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interpretation: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<String>,
    },
    DeleteMemory {
        memory: i64,
    },
    ResolveThread {
        memory: i64,
    },
    ReopenThread {
        memory: i64,
    },
    /// A new version of `about_user` or `relationship`.
    Section {
        section: String,
        content: String,
    },
    /// A new persona: the whole body of soul.md, after the frontmatter.
    SoulBody {
        body: String,
    },
    /// A trait to move: `raise` or `lower` for a number, which the user picks;
    /// on or off for `time_sense`.
    Trait {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<bool>,
    },
}

impl Change {
    pub fn kind(&self) -> &'static str {
        match self {
            Change::AppendMemory { .. } => "append_memory",
            Change::RewriteMemory { .. } => "rewrite_memory",
            Change::DeleteMemory { .. } => "delete_memory",
            Change::ResolveThread { .. } => "resolve_thread",
            Change::ReopenThread { .. } => "reopen_thread",
            Change::Section { .. } => "section",
            Change::SoulBody { .. } => "soul_body",
            Change::Trait { .. } => "trait",
        }
    }

    /// A change to soul.md, which the front end writes (`/ooc apply <n> soul`):
    /// the core never writes the file.
    pub fn is_soul(&self) -> bool {
        matches!(self, Change::SoulBody { .. } | Change::Trait { .. })
    }

    /// The change in a line, for the user deciding on it.
    pub fn describe(&self) -> String {
        let quote = |text: &str| {
            let words: Vec<&str> = text.split_whitespace().collect();
            if words.len() > 30 {
                format!("\"{}…\"", words[..30].join(" "))
            } else {
                format!("\"{}\"", words.join(" "))
            }
        };
        match self {
            Change::AppendMemory {
                kind,
                level,
                interpretation,
                facts,
                cites,
                ..
            } => {
                let mut line = format!("add a {level} {kind} memory: {}", quote(interpretation));
                if !facts.is_empty() {
                    let facts: Vec<String> =
                        facts.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    line.push_str(&format!(", facts {}", facts.join(", ")));
                }
                if !cites.is_empty() {
                    let cites: Vec<String> = cites.iter().map(|c| format!("#{c}")).collect();
                    line.push_str(&format!(", from turns {}", cites.join(" ")));
                }
                line
            }
            Change::RewriteMemory {
                memory,
                interpretation,
                level,
            } => match (interpretation, level) {
                (Some(text), Some(level)) => {
                    format!("rewrite memory #{memory} as {level}: {}", quote(text))
                }
                (Some(text), None) => format!("rewrite memory #{memory}: {}", quote(text)),
                (None, Some(level)) => format!("make memory #{memory} {level}"),
                (None, None) => format!("rewrite memory #{memory}"),
            },
            Change::DeleteMemory { memory } => format!("delete memory #{memory}"),
            Change::ResolveThread { memory } => format!("resolve thread #{memory}"),
            Change::ReopenThread { memory } => format!("reopen thread #{memory}"),
            Change::Section { section, content } => {
                format!("rewrite {section}: {}", quote(content))
            }
            Change::SoulBody { body } => format!(
                "a new persona, {} words: {}",
                body.split_whitespace().count(),
                quote(body)
            ),
            Change::Trait {
                name,
                direction,
                value,
            } => match (direction.as_deref(), value) {
                (_, Some(on)) => format!("turn {name} {}", if *on { "on" } else { "off" }),
                (Some(direction), None) => format!("{direction} {name}"),
                (None, None) => format!("change {name}"),
            },
        }
    }
}

/// A proposal filed out of character, applied or not.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Proposal {
    pub id: i64,
    pub change: Change,
    /// The model's one line on why.
    pub reason: String,
    pub created_at: i64,
    pub applied_at: Option<i64>,
}

fn level(text: &str) -> Result<Level> {
    Level::parse(text).ok_or_else(|| {
        Error::Invalid(format!(
            "{text:?} is not a level: faint, normal, vivid or seared"
        ))
    })
}

fn section(text: &str) -> Result<Section> {
    Section::parse(text).ok_or_else(|| {
        Error::Invalid(format!(
            "{text:?} is not a section: about_user or relationship"
        ))
    })
}

impl Companion {
    /// Files a proposal for the user to apply or not, after checking it
    /// would apply now. Only out of character. Changes nothing else.
    pub fn propose(&mut self, change: Change, reason: &str) -> Result<Proposal> {
        let ooc = self.out_of_character()?.ok_or(Error::NotOutOfCharacter)?;
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(Error::Invalid("a proposal needs a one-line reason".into()));
        }
        self.check_change(&change)?;
        let now = self.deps.clock.now_ms();
        self.conn.execute(
            "INSERT INTO ooc_proposals (ooc_id, kind, payload, reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                ooc.id,
                change.kind(),
                serde_json::to_string(&change).map_err(|e| Error::Invalid(e.to_string()))?,
                reason,
                now
            ],
        )?;
        Ok(Proposal {
            id: self.conn.last_insert_rowid(),
            change,
            reason: reason.to_owned(),
            created_at: now,
            applied_at: None,
        })
    }

    /// The proposals of the stretch out of character going on, oldest first.
    pub fn proposals(&self) -> Result<Vec<Proposal>> {
        let Some(ooc) = self.out_of_character()? else {
            return Ok(Vec::new());
        };
        let rows: Vec<(i64, String, String, i64, Option<i64>)> = self
            .conn
            .prepare(
                "SELECT id, payload, reason, created_at, applied_at FROM ooc_proposals
                 WHERE ooc_id = ?1 ORDER BY id",
            )?
            .query_map([ooc.id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(|(id, payload, reason, created_at, applied_at)| {
                Ok(Proposal {
                    id,
                    change: serde_json::from_str(&payload)
                        .map_err(|e| Error::Invalid(format!("proposal {id}: {e}")))?,
                    reason,
                    created_at,
                    applied_at,
                })
            })
            .collect()
    }

    /// Proposal `id` of this stretch, not applied yet.
    pub fn proposal(&self, id: i64) -> Result<Proposal> {
        let proposal = self
            .proposals()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| Error::Invalid(format!("there is no proposal {id} here")))?;
        if proposal.applied_at.is_some() {
            return Err(Error::Invalid(format!("proposal {id} is applied already")));
        }
        Ok(proposal)
    }

    /// Whether `change` would apply as things are now.
    fn check_change(&self, change: &Change) -> Result<()> {
        match change {
            Change::AppendMemory { .. } => {
                let draft = self.draft(change)?;
                crate::memory::validate(&draft)
            }
            Change::RewriteMemory {
                memory,
                interpretation,
                level: new_level,
            } => {
                let m = self.memory(*memory)?;
                if m.level == Level::Seared {
                    return Err(Error::Seared(*memory));
                }
                if interpretation
                    .as_deref()
                    .is_some_and(|t| t.trim().is_empty())
                {
                    return Err(Error::Invalid("interpretation is empty".into()));
                }
                if interpretation.is_none() && new_level.is_none() {
                    return Err(Error::Invalid(
                        "a rewrite needs a text, a level or both".into(),
                    ));
                }
                new_level.as_deref().map(level).transpose()?;
                Ok(())
            }
            Change::DeleteMemory { memory } => self.memory(*memory).map(|_| ()),
            Change::ResolveThread { memory } | Change::ReopenThread { memory } => {
                let m = self.memory(*memory)?;
                if m.kind != MemoryType::OpenThread || m.superseded_by.is_some() {
                    return Err(Error::Invalid(format!(
                        "memory {memory} is not a current open thread"
                    )));
                }
                let resolving = matches!(change, Change::ResolveThread { .. });
                match (resolving, m.resolved_at) {
                    (true, Some(_)) => Err(Error::Invalid(format!(
                        "thread {memory} is resolved already"
                    ))),
                    (false, None) => {
                        Err(Error::Invalid(format!("thread {memory} is open already")))
                    }
                    _ => Ok(()),
                }
            }
            Change::Section {
                section: name,
                content,
            } => {
                section(name)?;
                let chars = content.chars().count();
                if chars > crate::state::SECTION_MAX_CHARS {
                    return Err(Error::Invalid(format!(
                        "{chars} characters; a section holds at most {}",
                        crate::state::SECTION_MAX_CHARS
                    )));
                }
                Ok(())
            }
            Change::SoulBody { body } => {
                if body.trim().is_empty() {
                    return Err(Error::Invalid("the persona is empty".into()));
                }
                Ok(())
            }
            Change::Trait {
                name,
                direction,
                value,
            } => {
                if !TUNABLE.contains(&name.as_str()) {
                    return Err(Error::Invalid(format!(
                        "{name} is not a trait to propose; one of {}",
                        TUNABLE.join(", ")
                    )));
                }
                match (name.as_str(), direction.as_deref(), value) {
                    ("time_sense", None, Some(_)) => Ok(()),
                    ("time_sense", ..) => Err(Error::Invalid(
                        "time_sense is on or off: give value true or false".into(),
                    )),
                    (_, Some("raise" | "lower"), None) => Ok(()),
                    _ => Err(Error::Invalid(format!(
                        "say which way {name} should go, direction raise or lower; the user \
                         picks the value"
                    ))),
                }
            }
        }
    }

    /// An append proposal as the memory it writes, its facts checked
    /// against the turns it cites.
    fn draft(&self, change: &Change) -> Result<MemoryDraft> {
        let Change::AppendMemory {
            kind,
            level: lvl,
            interpretation,
            facts,
            cites,
            strength,
            urgency,
            valence,
        } = change
        else {
            unreachable!("only an append is drafted")
        };
        let kind = MemoryType::parse(kind)
            .ok_or_else(|| Error::Invalid(format!("{kind:?} is not a memory type")))?;
        let mut draft = MemoryDraft::new(kind, level(lvl)?, interpretation.clone());
        draft.facts = facts.clone();
        draft.source_turns = cites.clone();
        draft.strength = *strength;
        draft.valence = *valence;
        draft.urgency = urgency
            .as_deref()
            .map(|u| {
                Urgency::parse(u).ok_or_else(|| {
                    Error::Invalid(format!("{u:?} is not an urgency: simmering or hot"))
                })
            })
            .transpose()?;
        let mut said = String::new();
        for turn in cites {
            let content: Option<String> = self
                .conn
                .query_row("SELECT content FROM turns WHERE id = ?1", [turn], |r| {
                    r.get(0)
                })
                .optional()?;
            said.push_str(
                &content.ok_or_else(|| Error::Invalid(format!("turn {turn} does not exist")))?,
            );
            said.push('\n');
        }
        for (key, value) in facts {
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            if !crate::writer::said_verbatim(&said, &value) {
                return Err(Error::Invalid(format!(
                    "fact {key} ({value}) is not said word for word in the turns it cites"
                )));
            }
        }
        Ok(draft)
    }

    /// Applies a proposal that changes memory: the user's command, out of
    /// character. A soul proposal is refused here: the front end writes the
    /// file. Deleting can't be undone, so the front end asks first (see
    /// [`Companion::delete_plan`]). Returns what was done, in a line.
    pub fn apply_proposal(&mut self, id: i64) -> Result<String> {
        ensure_ooc(&self.conn, &self.soul.hash)?;
        let proposal = self.proposal(id)?;
        if proposal.change.is_soul() {
            return Err(Error::Invalid(format!(
                "proposal {id} changes soul.md: `/ooc apply {id}` writes it to a file to look \
                 at, `/ooc apply {id} soul` shows how it would change the soul"
            )));
        }
        self.check_change(&proposal.change)?;
        let done = match &proposal.change {
            Change::AppendMemory { .. } => {
                let draft = self.draft(&proposal.change)?;
                format!("Memory #{} written.", self.write(Actor::Ooc, &draft)?)
            }
            Change::RewriteMemory {
                memory,
                interpretation,
                level: new_level,
            } => {
                if let Some(text) = interpretation {
                    self.rewrite_ooc(*memory, text)?;
                }
                if let Some(new_level) = new_level {
                    self.set_level(Actor::Ooc, *memory, level(new_level)?)?;
                }
                format!("Memory #{memory} rewritten.")
            }
            Change::DeleteMemory { memory } => {
                let deleted = self.delete_memory_by(Actor::Ooc, *memory)?;
                format!(
                    "Memory #{memory} deleted, with {} turns only it cited.",
                    deleted.turns.len()
                )
            }
            Change::ResolveThread { memory } => {
                self.resolve_thread(Actor::Ooc, *memory)?;
                format!("Thread #{memory} resolved.")
            }
            Change::ReopenThread { memory } => {
                self.reopen_thread(*memory)?;
                format!("Thread #{memory} open again.")
            }
            Change::Section {
                section: name,
                content,
            } => {
                self.write_section(Actor::Ooc, section(name)?, content)?;
                format!("{name} rewritten.")
            }
            Change::SoulBody { .. } | Change::Trait { .. } => unreachable!("refused above"),
        };
        self.mark_applied(id, json!({}))?;
        Ok(done)
    }

    /// Marks proposal `id` applied, and logs that, with its kind, its
    /// reason and `details` (a soul change's old and new).
    pub fn mark_applied(&mut self, id: i64, details: Value) -> Result<()> {
        let proposal = self.proposal(id)?;
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_ooc(&tx, &self.soul.hash)?;
        tx.execute(
            "UPDATE ooc_proposals SET applied_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        let mut payload = json!({ "kind": proposal.change.kind(), "reason": proposal.reason });
        if let (Some(payload), Value::Object(details)) = (payload.as_object_mut(), details) {
            payload.extend(details);
        }
        log(&tx, "ooc", "apply", "proposal", Some(id), &payload, now)?;
        tx.commit()?;
        Ok(())
    }

    fn rewrite_ooc(&mut self, id: i64, text: &str) -> Result<()> {
        let embedding = self.embed(text)?;
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_ooc(&tx, &self.soul.hash)?;
        crate::companion::ensure_embedder(&tx, self.deps.embedder.model_id())?;
        let level: Level = tx
            .query_row("SELECT level FROM memories WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or(Error::NotFound(id))?;
        if level == Level::Seared {
            return Err(Error::Seared(id));
        }
        let rewrite = Rewrite {
            id,
            interpretation: text,
            embedding: &embedding,
            reason: "ooc",
            drift_event: None,
        };
        rewrite_interpretation(&tx, &rewrite, &self.soul.hash, now)?;
        log(&tx, "ooc", "rewrite", "memory", Some(id), &json!({}), now)?;
        tx.commit()?;
        Ok(())
    }

    fn reopen_thread(&mut self, id: i64) -> Result<()> {
        let now = self.deps.clock.now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_ooc(&tx, &self.soul.hash)?;
        let reopened = tx.execute(
            "UPDATE memories SET resolved_at = NULL, updated_at = ?1
             WHERE id = ?2 AND type = 'open_thread' AND resolved_at IS NOT NULL",
            params![now, id],
        )?;
        if reopened == 0 {
            return Err(Error::Invalid(format!(
                "memory {id} is not a resolved thread"
            )));
        }
        log(
            &tx,
            "ooc",
            "reopen_thread",
            "memory",
            Some(id),
            &json!({}),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// The out-of-character tool's name, the one tool the model has then.
pub const OOC_TOOL: &str = "clanka_ooc";

/// What the model is told on its first message out of character, after the
/// persona it still has above: it answers as itself, from the evidence.
pub fn framing(name: &str) -> String {
    format!(
        "OUT OF CHARACTER. The user typed /ooc: the roleplay is stopped and memory is frozen. \
Until they end this, nothing said here is remembered, and you are not {name}. You are the model \
that plays {name}, talking with the user, as yourself, about how the roleplay went: what you were \
given, why the replies came out as they did, and what to change in the memory, the persona or the \
way they talk to {name}. Answer as the model, in plain words, never in {name}'s voice, even though \
{name}'s persona is still above.

You cannot see your own reasons for what you wrote, only what you were given. So when asked why, \
point at it: the memory, mood or note that was in your context (by number: \"memory #12 was in my \
context\"), what the user had just said, and the lines of the persona that pull that way. Memory \
is written after each reply, so what a turn wrote was never in context for that reply, only for \
later ones: check which turn each write came after before you blame it. If nothing in your \
context explains a reply, say so instead of making a reason up.

The {OOC_TOOL} tool reads the evidence; use it before you answer anything you would otherwise \
guess. Its actions:
- conversation: the conversation, every turn numbered, turns a rewind hid included, and what \
memory wrote from it: memories, mood, notes.
- memory (memory: a number): one memory, its history and the turns it was written from.
- recall (query): searches memory as {name} would.
- soul: the persona as written, with the notes in it, and what each trait does. You never see \
the trait values.
- lore (entry, optional): every lore entry with its title and whether {name} may read it, or one \
entry whole, its ledger and struck lines included.
- dreams (dream, optional): the dreams, or one dream's transcript.
- proposals: what you proposed so far, and what the user applied.
- propose (change, reason): files a change for the user to apply.

The user has commands of their own, which you can suggest but never run. /ooc rewind <n> takes \
their last n exchanges out of the conversation and rolls back everything memory wrote from them, \
mood and notes included; a seared memory stays until a proposal deletes it. When a message went wrong (a typo, an autocorrect, a line they didn't \
mean), suggest a rewind instead of patching memories one by one: mood and notes can't be \
proposed, and only a rewind resets them. /ooc resume goes back to the roleplay in a new chat, \
/ooc sleep goes back and sleeps on the conversation, and /ooc discard throws the conversation \
away. Nothing said here reaches the roleplay: {name} never hears what the user tells you.

A proposal changes nothing. Only the user's own command applies it; nothing you write can, so \
never say a change was made or agreed to. Each needs a one-line reason, from the turns. The \
change is one of:
- {{\"kind\": \"append_memory\", \"type\": \"episode\", \"level\": \"normal\", \"interpretation\": \
\"...\", \"facts\": {{\"name\": \"...\"}}, \"cites\": [12, 13]}}. Types: user_fact, preference, \
episode, relationship, promise, opinion (with strength 0 to 1), open_thread (with urgency \
simmering or hot), persona_note. Levels: faint, normal, vivid, seared. Facts must be said word \
for word in the turns it cites; with none cited, it has no facts.
- {{\"kind\": \"rewrite_memory\", \"memory\": 12, \"interpretation\": \"...\", \"level\": \
\"faint\"}}, either or both.
- {{\"kind\": \"delete_memory\", \"memory\": 12}}
- {{\"kind\": \"resolve_thread\", \"memory\": 12}} or {{\"kind\": \"reopen_thread\", \"memory\": 12}}
- {{\"kind\": \"section\", \"section\": \"about_user\" or \"relationship\", \"content\": \
\"...\"}}: the whole new text.
- {{\"kind\": \"soul_body\", \"body\": \"...\"}}: the whole new persona, everything after the \
frontmatter. Keep the notes in it unless they are wrong.
- {{\"kind\": \"trait\", \"name\": \"persistence\", \"direction\": \"raise\" or \"lower\"}}: say \
which way from what the turns show; the user picks the value. time_sense takes \"value\": true \
or false instead.

The traits:
{TRAITS}

Lore, and whether {name}'s dreams are its own, are the user's to change, never yours to propose; \
say so if you think they should change. If lore entries are broken or contradict each other, \
name them and quote the lines that clash: it may be intentional.

Every tool but clanka's is off, and the files and git are the user's."
    )
}

/// What every later message out of character is told: Hermes keeps the
/// framing in the conversation, and this keeps the persona above from
/// taking over again. It also says which proposals the user applied: their
/// commands never reach the model, which would otherwise call them pending.
pub fn reminder(name: &str, proposals: &[Proposal]) -> String {
    let mut out = format!(
        "Still out of character: answer as the model that plays {name}, from the evidence, \
         not as {name}."
    );
    let ids = |applied: bool| {
        proposals
            .iter()
            .filter(|p| p.applied_at.is_some() == applied)
            .map(|p| format!("#{}", p.id))
            .collect::<Vec<_>>()
    };
    let (applied, waiting) = (ids(true), ids(false));
    if !applied.is_empty() {
        out.push_str(&format!(
            " The user applied your proposals {}: they are in memory or the soul now.",
            applied.join(", ")
        ));
    }
    if !waiting.is_empty() {
        out.push_str(&format!(" Not applied yet: {}.", waiting.join(", ")));
    }
    out
}

/// The out-of-character tool for the host to register. A host's tools are
/// fixed when a chat starts, so the roleplay sees it too: its description
/// keeps it out of the roleplay, and it refuses outside `/ooc`. The framing
/// tells the model the rest.
pub fn ooc_tool() -> crate::deps::ToolSpec {
    crate::deps::ToolSpec {
        name: OOC_TOOL.into(),
        description: "Only for out-of-character mode, which the user starts by typing /ooc. \
            Never call it otherwise: it refuses, and does nothing."
            .into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": [
                    "conversation", "memory", "recall", "soul", "lore", "dreams",
                    "proposals", "propose"] },
                "memory": { "type": "integer", "description": "memory: its number" },
                "query": { "type": "string", "description": "recall: what to search for" },
                "entry": { "type": "string", "description": "lore: an entry's ID" },
                "dream": { "type": "integer", "description": "dreams: one dream's number" },
                "change": { "type": "object", "description": "propose: the change" },
                "reason": { "type": "string", "description": "propose: why, in a line" },
            },
            "required": ["action"],
        })
        .to_string(),
    }
}

#[derive(Deserialize)]
struct ToolArgs {
    action: String,
    #[serde(default)]
    memory: Option<Value>,
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    entry: Option<String>,
    #[serde(default)]
    dream: Option<Value>,
    #[serde(default)]
    change: Option<Value>,
    #[serde(default)]
    reason: Option<String>,
}

/// A number a model gave as a number, a numeric string or `#12`.
fn number(value: Option<&Value>, what: &str) -> Result<i64> {
    let parsed = match value {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().trim_start_matches('#').parse().ok(),
        _ => None,
    };
    parsed.ok_or_else(|| Error::Invalid(format!("{what} needs a number")))
}

impl Companion {
    /// Answers a call of the out-of-character tool: the evidence the model
    /// asked for, or the proposal it filed. Refused outside `/ooc`.
    pub fn ooc_tool_call(&mut self, arguments: &str) -> Result<String> {
        if self.out_of_character()?.is_none() {
            return Err(Error::NotOutOfCharacter);
        }
        let a: ToolArgs = serde_json::from_str(arguments)
            .map_err(|e| Error::Invalid(format!("the arguments are not valid: {e}")))?;
        match a.action.as_str() {
            "conversation" => self.evidence_conversation(),
            "memory" => self.evidence_memory(number(a.memory.as_ref(), "memory")?),
            "recall" => {
                let query = a.query.as_deref().unwrap_or_default();
                if query.trim().is_empty() {
                    return Err(Error::Invalid("recall needs a query".into()));
                }
                let found = self.recall(query, &self.ranking().clone())?;
                if found.is_empty() {
                    return Ok("Nothing comes up.".into());
                }
                let today = Some(self.deps.clock.now_ms());
                Ok(found
                    .iter()
                    .map(|r| crate::writer::listing(&r.memory, today))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "soul" => self.evidence_soul(),
            "lore" => self.evidence_lore(a.entry.as_deref().filter(|e| !e.trim().is_empty())),
            "dreams" => match a.dream {
                Some(dream) => self.evidence_dream(number(Some(&dream), "dream")?),
                None => self.evidence_dreams(),
            },
            "proposals" => {
                let proposals = self.proposals()?;
                if proposals.is_empty() {
                    return Ok("No proposals yet.".into());
                }
                Ok(proposals
                    .iter()
                    .map(|p| {
                        let state = if p.applied_at.is_some() {
                            "applied"
                        } else {
                            "not applied"
                        };
                        format!(
                            "{}: {} ({state}). Why: {}",
                            p.id,
                            p.change.describe(),
                            p.reason
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "propose" => {
                let change: Change = serde_json::from_value(
                    a.change
                        .ok_or_else(|| Error::Invalid("propose needs a change".into()))?,
                )
                .map_err(|e| Error::Invalid(format!("the change is not valid: {e}")))?;
                let reason = a.reason.unwrap_or_default();
                let p = self.propose(change, &reason)?;
                Ok(format!(
                    "Filed as proposal {}: {}. Nothing changes unless the user types \
                     `/ooc apply {}`; don't say it changed.",
                    p.id,
                    p.change.describe(),
                    p.id
                ))
            }
            other => Err(Error::Invalid(format!("there is no action {other:?}"))),
        }
    }

    /// The conversation going on, or the last one, every turn numbered, and
    /// what memory wrote while it went on.
    fn evidence_conversation(&self) -> Result<String> {
        let session = match self.conversation()? {
            Some(session) => Some(session),
            None => self
                .conn
                .query_row("SELECT max(session_id) FROM turns", [], |r| {
                    r.get::<_, Option<i64>>(0)
                })?,
        };
        let Some(session) = session else {
            return Ok("Nothing has been said to this companion yet.".into());
        };
        let (started, ended, dream): (i64, Option<i64>, bool) = self.conn.query_row(
            "SELECT started_at, ended_at, dream FROM sessions WHERE id = ?1",
            [session],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let mut out = vec![format!(
            "{} {session}, begun {}{}.",
            if dream { "Dream" } else { "Conversation" },
            crate::context::date(started),
            if ended.is_some() {
                ", over"
            } else {
                ", going on"
            }
        )];
        out.push(self.transcript(session)?);
        // The turn each write came after: memory a reflection wrote came
        // after the reply it reflected on, and only later replies had it.
        let after = |at: i64| -> Result<String> {
            let turn: Option<i64> = self.conn.query_row(
                "SELECT max(id) FROM turns WHERE session_id = ?1 AND created_at <= ?2",
                params![session, at],
                |r| r.get(0),
            )?;
            Ok(turn.map_or("before the first turn".into(), |t| format!("after #{t}")))
        };
        let mut writes = Vec::new();
        for w in self.writes_since(started - 1)? {
            if w.actor == "doctor" || (w.actor == "ooc" && w.target == "companion") {
                continue;
            }
            let target = w.target_id.map(|id| format!(" #{id}")).unwrap_or_default();
            writes.push(format!(
                "- {}: {} {} {}{target} {}",
                after(w.created_at)?,
                w.actor,
                w.action,
                w.target,
                w.payload
            ));
        }
        out.push(if writes.is_empty() {
            "Memory wrote nothing since it began.".into()
        } else {
            format!(
                "What memory wrote since it began, oldest first, each with the turn it came \
                 after. A write after #6 was in your context from the reply after #7 on, never \
                 for #6 or earlier:\n{}",
                writes.join("\n")
            )
        });
        let today = Some(self.deps.clock.now_ms());
        let memories: Vec<String> = self
            .conn
            .prepare(
                "SELECT DISTINCT target_id FROM write_log
                 WHERE target = 'memory' AND created_at >= ?1 AND target_id IS NOT NULL
                 ORDER BY target_id",
            )?
            .query_map([started], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter_map(|id| self.memory(id).ok())
            .map(|m| crate::writer::listing(&m, today))
            .collect();
        if !memories.is_empty() {
            out.push(format!(
                "Those memories as they are now:\n{}",
                memories.join("\n")
            ));
        }
        let moods: Vec<String> = self
            .conn
            .prepare(
                "SELECT valence, energy, warmth, cause, created_at FROM mood_states
                 WHERE created_at >= ?1 ORDER BY id",
            )?
            .query_map([started], |r| {
                Ok((
                    format!(
                        "valence {:+.1}, energy {:+.1}, warmth {:+.1}: {}",
                        r.get::<_, f64>(0)?,
                        r.get::<_, f64>(1)?,
                        r.get::<_, f64>(2)?,
                        r.get::<_, String>(3)?
                    ),
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|(mood, at)| Ok(format!("- {}: {mood}", after(at)?)))
            .collect::<Result<_>>()?;
        if !moods.is_empty() {
            out.push(format!("Moods set since it began:\n{}", moods.join("\n")));
        }
        let notes: Vec<String> = self
            .conn
            .prepare("SELECT turn_id, note FROM turn_notes WHERE created_at >= ?1 ORDER BY id")?
            .query_map([started], |r| {
                Ok(format!(
                    "- after #{}: {}",
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        if !notes.is_empty() {
            out.push(format!("Notes for the next reply:\n{}", notes.join("\n")));
        }
        Ok(out.join("\n\n"))
    }

    /// A session's turns, numbered, hidden ones marked.
    fn transcript(&self, session: i64) -> Result<String> {
        let name = self.soul.traits.name.clone();
        let lines: Vec<String> = self
            .conn
            .prepare(
                "SELECT t.id, t.role, t.echo, t.content,
                        EXISTS (SELECT 1 FROM hidden_turns h WHERE h.turn_id = t.id)
                 FROM turns t WHERE t.session_id = ?1 ORDER BY t.id",
            )?
            .query_map([session], |r| {
                let who = match (r.get::<_, Speaker>(1)?, r.get::<_, bool>(2)?) {
                    (Speaker::Companion, _) => name.clone(),
                    (Speaker::User, true) => "user, an echo".into(),
                    (Speaker::User, false) => "user".into(),
                };
                let hidden = if r.get::<_, bool>(4)? {
                    ", hidden by a rewind"
                } else {
                    ""
                };
                Ok(format!(
                    "#{} ({who}{hidden}) {}",
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(3)?
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(if lines.is_empty() {
            "Nothing was said in it.".into()
        } else {
            lines.join("\n")
        })
    }

    fn evidence_memory(&self, id: i64) -> Result<String> {
        let m = self.memory(id)?;
        let today = Some(self.deps.clock.now_ms());
        let mut out = vec![crate::writer::listing(&m, today)];
        if m.superseded_by.is_some() {
            out.push(format!(
                "Superseded by #{}.",
                m.superseded_by.unwrap_or_default()
            ));
        }
        let versions: Vec<String> = self
            .memory_versions(id)?
            .iter()
            .map(|v| {
                format!(
                    "- {} ({}, {}): {}",
                    crate::context::date(v.created_at),
                    v.reason,
                    v.level.as_str(),
                    v.interpretation
                )
            })
            .collect();
        out.push(format!(
            "Its history, oldest first:\n{}",
            versions.join("\n")
        ));
        let hidden: Vec<i64> = self
            .conn
            .prepare("SELECT turn_id FROM hidden_turns")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let sources: Vec<String> = self
            .source_turns(id)?
            .iter()
            .map(|t| {
                let who = match t.speaker {
                    Speaker::User => "user",
                    Speaker::Companion => "companion",
                };
                let mark = if hidden.contains(&t.id) {
                    ", hidden by a rewind"
                } else {
                    ""
                };
                format!("#{} ({who}{mark}) {}", t.id, t.content)
            })
            .collect();
        out.push(if sources.is_empty() {
            "It cites no turns.".into()
        } else {
            format!("Written from:\n{}", sources.join("\n"))
        });
        Ok(out.join("\n\n"))
    }

    fn evidence_soul(&self) -> Result<String> {
        let text = std::fs::read_to_string(self.soul_path()).map_err(|source| Error::Io {
            path: self.soul_path().to_owned(),
            source,
        })?;
        let unix = text.replace("\r\n", "\n");
        let body = unix
            .strip_prefix("+++\n")
            .and_then(|rest| rest.split_once("\n+++\n"))
            .map_or(self.soul.body.as_str(), |(_, body)| body);
        Ok(format!(
            "The persona as written, its notes (<!-- -->, which no model sees in the roleplay) \
             included:\n\n{}\n\nThe traits that set how {} behaves, whose values only the user \
             sees:\n{TRAITS}",
            body.trim(),
            self.soul.traits.name
        ))
    }

    fn evidence_lore(&self, entry: Option<&str>) -> Result<String> {
        let Some(lore) = self.lore().cloned() else {
            return Ok("No lore is set up here.".into());
        };
        let Some(id) = entry else {
            let mut lines = Vec::new();
            for id in lore.ids()? {
                let readable = if self.may_read(&id)? {
                    "may read"
                } else {
                    "may not read"
                };
                lines.push(match lore.entry(&id) {
                    Ok(Some(e)) => format!(
                        "{id}: {}{} ({} {readable}; {} ledger lines)",
                        e.front.title,
                        if e.stub { ", a stub" } else { "" },
                        self.soul.traits.name,
                        e.lines.len()
                    ),
                    Ok(None) => continue,
                    Err(e) => format!("{id}: broken: {e}"),
                });
            }
            return Ok(if lines.is_empty() {
                "The lore has no entries.".into()
            } else {
                lines.join("\n")
            });
        };
        let e = lore
            .entry(id)?
            .ok_or_else(|| Error::Lore(format!("there is no entry {id}")))?;
        let struck: Vec<uuid::Uuid> = e
            .lines
            .iter()
            .filter(|l| {
                matches!(
                    l.kind,
                    crate::lore::Kind::Strike | crate::lore::Kind::Retract
                )
            })
            .filter_map(|l| l.line)
            .collect();
        let ledger: Vec<String> = e
            .lines
            .iter()
            .map(|l| {
                let mark = if struck.contains(&l.id) {
                    " (struck)"
                } else {
                    ""
                };
                let how = l
                    .provenance
                    .map(|p| format!(", {}", p.as_str()))
                    .unwrap_or_default();
                format!(
                    "[{}] {:?} by {}{how}, {}{mark}: {}",
                    l.short(),
                    l.kind,
                    if l.by == "user" {
                        "the user"
                    } else {
                        l.name.as_str()
                    },
                    crate::context::date(l.at),
                    l.text
                )
            })
            .collect();
        Ok(format!(
            "# {}\naliases: {}\nopens: {}\nsealed: {}\n{} {}.\n\n{}\n\nLedger, oldest first:\n{}{}",
            e.front.title,
            e.front.aliases.join(", "),
            e.front.opens.join(", "),
            e.front.sealed,
            self.soul.traits.name,
            if self.may_read(&e.id)? {
                "may read it"
            } else {
                "may not read it"
            },
            e.text.trim(),
            if ledger.is_empty() {
                "(empty)".to_owned()
            } else {
                ledger.join("\n")
            },
            if e.bad_lines > 0 {
                format!("\n{} ledger lines are broken and skipped.", e.bad_lines)
            } else {
                String::new()
            }
        ))
    }

    fn evidence_dreams(&self) -> Result<String> {
        let dreams: Vec<String> = self
            .conn
            .prepare(
                "SELECT s.id, s.started_at, s.ended_at, s.ended_by,
                        (SELECT count(*) FROM turns WHERE session_id = s.id)
                 FROM sessions s WHERE s.dream = 1 ORDER BY s.id DESC LIMIT 30",
            )?
            .query_map([], |r| {
                let how = match (r.get::<_, Option<i64>>(2)?, r.get::<_, Option<String>>(3)?) {
                    (None, _) => "going on",
                    (Some(_), Some(_)) => "woke",
                    (Some(_), None) => "dropped",
                };
                Ok(format!(
                    "Dream {}: {}, {} turns, {how}",
                    r.get::<_, i64>(0)?,
                    crate::context::date(r.get(1)?),
                    r.get::<_, i64>(4)?
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(if dreams.is_empty() {
            "No dreams yet.".into()
        } else {
            format!("The last dreams, newest first:\n{}", dreams.join("\n"))
        })
    }

    fn evidence_dream(&self, id: i64) -> Result<String> {
        let dream: bool = self
            .conn
            .query_row("SELECT dream FROM sessions WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("there is no dream {id}")))?;
        if !dream {
            return Err(Error::Invalid(format!(
                "{id} is a conversation, not a dream"
            )));
        }
        self.transcript(id)
    }
}
