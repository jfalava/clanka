//! Assembling one turn's context, in the design's fixed order and within a
//! token budget:
//!
//! 1. Persona with core values: always included, never truncated.
//! 2. Editable soul sections.
//! 3. What the user told the companion about themselves.
//! 4. Mood.
//! 5. The last turn note.
//! 6. Hot threads.
//! 7. Recalled memories.
//! 8. The current session's turns, newest first, within the conversation's
//!    own allowance ([`Companion::session_tokens`]).
//!
//! Parts 1–7 share the memory budget ([`Companion::memory_tokens`]). Each is
//! included only if it fits in what earlier parts left over, in the order
//! above except that recalled memories take theirs before hot threads, so
//! the threads, the same on every turn, never crowd out what this message
//! brings up. A list stops at its first item that doesn't fit, so
//! lower-ranked items go first. For a host that replays its history,
//! [`Companion::assemble_new`] leaves out what the model already saw before
//! anything takes the budget. The conversation is measured against its own
//! allowance, so a companion with more memories doesn't tire sooner. Hosts
//! that keep their own history (Hermes) take the parts they need from
//! [`Context`] instead of [`Context::render`].

use crate::companion::meta;
use crate::model::{Level, MemoryType, Section, Speaker, Urgency};
use crate::{Companion, Error, Memory, Mood, Ranking, Recalled, Result};
use rusqlite::OptionalExtension;

/// A deliberately high token estimate (one token per 3 characters), so a
/// budget computed with it doesn't overflow the model's window.
pub fn estimate_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(3)
}

/// Most of what the user told about themselves shown on a turn.
const TOLD_LIMIT: i64 = 12;

const TIRED_HINT: &str = "You're getting tired. Your replies get shorter.";
const SLEEPY_HINT: &str = "You're very tired. Ask to sleep soon, but don't force it.";
const LET_GO_HINT: &str = "You've pushed back on the user a lot lately. Let the next disagreement go, unless it touches a core value.";

/// Tokens set aside for the hints `render` may add (tiredness, letting go).
pub fn hints_reserve() -> usize {
    [
        SLEEPY_HINT,
        TIRED_HINT,
        crate::dream::FADING_HINT,
        crate::dream::WAKING_HINT,
    ]
    .map(estimate_tokens)
    .into_iter()
    .max()
    .unwrap_or(0)
        + estimate_tokens(LET_GO_HINT)
}

/// Most that time away shifts the companion's warmth, reached after [`TIME_AWAY_FULL_HOURS`].
pub const TIME_AWAY_MAX: f64 = 0.3;
pub const TIME_AWAY_FULL_HOURS: f64 = 72.0;
/// Time away never pushes warmth below this: cooler, never hostile.
pub const TIME_AWAY_FLOOR: f64 = -0.3;
/// Your messages in the new session over which the effect fades out.
pub const TIME_AWAY_FADE_TURNS: f64 = 4.0;

/// How long the user was gone and what it did to the companion's warmth this turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeAway {
    pub hours: f64,
    pub warmth_shift: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    pub id: i64,
    pub speaker: Speaker,
    pub content: String,
}

/// How tired the companion is, from how much of the conversation's allowance the
/// current session already fills. The soul's `tired_at` and `sleep_at` set the steps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fatigue {
    Rested,
    /// Between `tired_at` and `sleep_at`: 0 just past `tired_at`, 1 at `sleep_at`.
    Tired(f64),
    /// Past `sleep_at`: the companion asks to sleep, but never forces it.
    Sleepy,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Context {
    pub persona: String,
    /// The companion is dreaming.
    pub dreaming: bool,
    /// In a dream, what the reply model is told after the persona (see
    /// [`crate::dream::hint`]). Left out on later turns for a host that
    /// replays it ([`Companion::assemble_new`]).
    pub dream: Option<String>,
    /// The lore open in the conversation and an index of the rest, within
    /// its own allotment ([`Companion::lore_context`]). Set by the front end,
    /// which knows the session the turn is in.
    pub lore: Option<String>,
    pub sections: Vec<(Section, String)>,
    /// The companion's mood, with any time-away shift already applied.
    pub mood: Option<Mood>,
    /// Only for souls with `time_sense`, early in a session after a gap.
    pub time_away: Option<TimeAway>,
    /// Now, in milliseconds since the Unix epoch, for souls with `time_sense`:
    /// each memory is shown with how long ago it happened.
    pub today: Option<i64>,
    pub turn_note: Option<String>,
    /// What the user told the companion about themselves ([`Companion::told`]),
    /// on every turn, whether or not this message brings it up.
    pub told: Vec<Memory>,
    pub hot_threads: Vec<Memory>,
    pub memories: Vec<Recalled>,
    /// Session turns that fit, oldest first. Older ones are dropped first.
    pub turns: Vec<Turn>,
    /// Session turns left out: past the conversation's allowance.
    pub omitted_turns: usize,
    pub fatigue: Fatigue,
    /// Fatigue as it was for the previous exchange of this session, so a host
    /// that replays its history ([`Companion::assemble_new`]) shows each step
    /// (tired, then sleepy) once instead of on every turn after it.
    pub fatigue_before: Fatigue,
    /// The session fills its whole allowance. A dream ends with this reply.
    pub spent: bool,
    /// Estimated tokens of the whole conversation so far, the left-out turns
    /// included.
    pub conversation_tokens: usize,
    /// The conversation's allowance it was measured against.
    pub allowance: usize,
    /// At the pushback limit: the companion should let the next opinion clash go.
    pub let_go: bool,
    /// Estimated tokens of the memory parts, the persona, the current message
    /// and the [`hints_reserve`]: what the memory budget holds. The session's
    /// turns are measured against the allowance instead.
    pub tokens: usize,
}

impl Companion {
    /// Now, for a soul with a sense of time: it also knows how long ago it
    /// kept something. `None` for a soul without.
    pub(crate) fn today(&self) -> Option<i64> {
        self.soul
            .traits
            .time_sense
            .then(|| self.deps.clock.now_ms())
    }

    /// The context for answering `message`, your current message (not yet
    /// recorded): memory within `budget` estimated tokens, and the session's
    /// turns within the conversation's allowance ([`Companion::session_tokens`]).
    pub fn assemble(&self, message: &str, budget: usize, ranking: &Ranking) -> Result<Context> {
        self.build(message, budget, ranking, false)
    }

    /// [`Companion::assemble`] for a host that keeps its own history and
    /// replays every message, so whatever one turn injects is paid for again
    /// on every later turn: what the model already saw earlier in the open
    /// session is left out before it takes any of the budget. The session's
    /// first message gets everything; later ones only what changed since the
    /// last time you spoke, plus memories not yet recalled this session. Hot
    /// threads and memories count as seen once [`Companion::mark_recalled`]
    /// records them.
    pub fn assemble_new(&self, message: &str, budget: usize, ranking: &Ranking) -> Result<Context> {
        self.build(message, budget, ranking, true)
    }

    fn build(
        &self,
        message: &str,
        budget: usize,
        ranking: &Ranking,
        replay: bool,
    ) -> Result<Context> {
        if meta(&self.conn, "persona_hash")?.as_deref() != Some(self.soul.hash.as_str()) {
            return Err(Error::PersonaUnresolved);
        }
        let persona = self.soul.persona();
        let dreaming = crate::dream::open_dream(&self.conn)?.is_some();
        let seen = if replay { self.seen()? } else { None };
        let unseen = |m: &Memory| seen.is_none_or(|s| m.last_recalled_session != Some(s.session));
        let changed = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> Result<bool> {
            let Some(seen) = seen else { return Ok(true) };
            let newest: Option<i64> = self.conn.query_row(sql, params, |r| r.get(0))?;
            Ok(newest.is_some_and(|t| t >= seen.since))
        };
        // Like the persona, never left out: it is what makes this a dream.
        // Said on the dream's first turn; a replaying host keeps saying it.
        let dream = (dreaming && seen.is_none()).then(|| crate::dream::hint(&self.soul));
        let mut left = Budget {
            total: budget,
            used: estimate_tokens(&persona)
                + estimate_tokens(message)
                + dream.as_deref().map_or(0, estimate_tokens),
        };
        let mut fits = |text: &str| left.take(text);

        let mut sections = Vec::new();
        for section in [Section::AboutUser, Section::Relationship] {
            if let Some(content) = self.section(section)?
                && !content.trim().is_empty()
                && changed(
                    "SELECT max(created_at) FROM soul_section_versions WHERE name = ?1",
                    &[&section],
                )?
            {
                if !fits(&render_section(section, &content)) {
                    break;
                }
                sections.push((section, content));
            }
        }
        let mut mood = self.mood()?;
        // A dream has no time in it: no time away, no ages.
        let time_away = match &mut mood {
            Some(m) if !dreaming => self.apply_time_away(m)?,
            _ => None,
        };
        // A soul with a sense of time also knows how long ago something happened.
        let today = self.today().filter(|_| !dreaming);
        let all_told = self.told()?;
        let mut told = Vec::new();
        for memory in all_told.iter().cloned() {
            if !unseen(&memory) {
                continue;
            }
            if !fits(&render_memory(&memory, today)) {
                break;
            }
            told.push(memory);
        }
        // A time-away shift is this turn's own; otherwise the mood is as last shown.
        let mood_new =
            time_away.is_some() || changed("SELECT max(created_at) FROM mood_states", &[])?;
        let mood = mood.filter(|m| mood_new && fits(&render_mood(m)));
        // The note is the writer's, for the next waking reply.
        let note_new = changed("SELECT max(created_at) FROM turn_notes", &[])?;
        let turn_note = self
            .last_turn_note()?
            .map(|(_, note)| note)
            .filter(|_| !dreaming && note_new)
            .filter(|n| fits(&render_note(n)));

        // What this message brings up goes before the hot threads, which are
        // the same on every turn: however many there are, they never crowd it
        // out. A hot thread is shown as one and a told fact as told, never
        // as a recalled memory, even when there was no room for them. A
        // memory the model already saw still takes its place among the most
        // relevant: it is in the replayed history, and what ranks below it
        // isn't brought up in its stead.
        let hot = self.hot_threads()?;
        let mut memories = Vec::new();
        let skip = |m: &Memory| all_told.iter().chain(&hot).any(|t| t.id == m.id);
        for recalled in self.recall_skipping(message, ranking, skip)? {
            if !unseen(&recalled.memory) {
                continue;
            }
            if !fits(&render_memory(&recalled.memory, today)) {
                break;
            }
            memories.push(recalled);
        }
        let mut hot_threads = Vec::new();
        for memory in hot {
            if !unseen(&memory) {
                continue;
            }
            if !fits(&render_memory(&memory, today)) {
                break;
            }
            hot_threads.push(memory);
        }

        // The conversation has an allowance of its own: however much memory a
        // companion has gathered, it doesn't shorten the conversation.
        let allowance = self.session_tokens;
        let session = self.session_turns()?;
        let session_tokens: usize = session.iter().map(|t| estimate_tokens(&t.content)).sum();
        let mut said = Budget {
            total: allowance,
            used: 0,
        };
        let mut turns = Vec::new();
        for turn in session.iter().rev() {
            if !said.take(&turn.content) {
                break;
            }
            turns.push(turn.clone());
        }
        turns.reverse();

        let traits = &self.soul.traits;
        let mut now = fatigue(traits, session_tokens, allowance);
        // The previous exchange saw the session up to your last message.
        let last_user = session.iter().rposition(|t| t.speaker == Speaker::User);
        let before: usize = session[..last_user.unwrap_or(0)]
            .iter()
            .map(|t| estimate_tokens(&t.content))
            .sum();
        let fatigue_before = fatigue(traits, before, allowance);
        // A step of tiredness is said once; a replaying host keeps saying it.
        if seen.is_some() && std::mem::discriminant(&now) == std::mem::discriminant(&fatigue_before)
        {
            now = Fatigue::Rested;
        }

        let (pushbacks, limit) = self.pushback_pressure()?;
        Ok(Context {
            // Nothing is kept of a dream as it happens, pushbacks included.
            let_go: !dreaming && pushbacks >= limit,
            spent: session_tokens >= allowance,
            conversation_tokens: session_tokens,
            allowance,
            dreaming,
            dream,
            lore: None,
            time_away,
            today,
            persona,
            sections,
            mood,
            turn_note,
            told,
            hot_threads,
            omitted_turns: session.len() - turns.len(),
            memories,
            turns,
            fatigue: now,
            fatigue_before,
            tokens: left.used,
        })
    }

    /// What a replaying host's model already saw: the open session and when
    /// you last spoke in it. `None` before your first message in it, when the
    /// model has seen nothing of it.
    fn seen(&self) -> Result<Option<Seen>> {
        let last: Option<(i64, i64)> = self
            .conn
            .query_row(
                "SELECT session_id, max(created_at) FROM kept_turns WHERE role = 'user'
                 AND session_id = (SELECT id FROM sessions WHERE ended_at IS NULL ORDER BY id DESC LIMIT 1)",
                [],
                |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?)),
            )
            .map(|(s, t)| s.zip(t))?;
        Ok(last.map(|(session, since)| Seen { session, since }))
    }

    /// Shifts warmth by how long the user was gone: warmer if the last session
    /// ended on good terms, cooler if not. Fades over your first messages back.
    /// How it ended is the last mood from before this conversation: the night's
    /// sleep and the reflections still running at goodnight write theirs after
    /// the session has ended.
    fn apply_time_away(&self, mood: &mut Mood) -> Result<Option<TimeAway>> {
        if !self.soul.traits.time_sense {
            return Ok(None);
        }
        // Dreams aren't time together.
        let ended: Option<i64> = self.conn.query_row(
            "SELECT max(ended_at) FROM sessions WHERE ended_at IS NOT NULL AND dream = 0",
            [],
            |r| r.get(0),
        )?;
        let Some(ended) = ended else { return Ok(None) };
        let now = self.deps.clock.now_ms();
        // Time out of character was spent together, not apart.
        let hours = (now - ended - self.ooc_time_since(ended, now)?) as f64 / 3_600_000.0;
        let said: i64 = self.conn.query_row(
            "SELECT count(*) FROM kept_turns WHERE role = 'user' AND session_id =
               (SELECT id FROM sessions WHERE ended_at IS NULL AND dream = 0 AND started_at > ?1
                ORDER BY id DESC LIMIT 1)",
            [ended],
            |r| r.get(0),
        )?;
        let fade = 1.0 - said as f64 / TIME_AWAY_FADE_TURNS;
        let parted: Option<f64> = self
            .conn
            .query_row(
                "SELECT valence FROM mood_states WHERE created_at <= coalesce(
                   (SELECT min(started_at) FROM sessions WHERE dream = 0 AND started_at > ?1), ?2)
                 ORDER BY id DESC LIMIT 1",
                [ended, now],
                |r| r.get(0),
            )
            .optional()?;
        let Some(parted) = parted else {
            return Ok(None);
        };
        if hours < 1.0 || fade <= 0.0 {
            return Ok(None);
        }
        let strength = TIME_AWAY_MAX * (hours / TIME_AWAY_FULL_HOURS).min(1.0) * fade;
        let before = mood.warmth;
        mood.warmth = if parted >= 0.0 {
            (before + strength).min(1.0)
        } else {
            (before - strength).max(before.min(TIME_AWAY_FLOOR))
        };
        mood.cause = format!(
            "{} It's been about {hours:.0} hours since you last talked.",
            mood.cause
        );
        Ok(Some(TimeAway {
            hours,
            warmth_shift: mood.warmth - before,
        }))
    }

    /// What the user told the companion about themselves (user facts and
    /// preferences, in their words), shown on every turn because recall would
    /// bury them: who they are rarely matches what is being said. Most
    /// important first, as this companion leveled them, then most recalled, so
    /// what each soul cares about is what it keeps in view; at most
    /// [`TOLD_LIMIT`].
    pub(crate) fn told(&self) -> Result<Vec<Memory>> {
        let ids: Vec<i64> = self
            .conn
            .prepare(
                "SELECT id FROM memories
                 WHERE type IN (?1, ?2) AND status = 'active' AND dreamt = 0
                 ORDER BY CASE level WHEN 'seared' THEN 3 WHEN 'vivid' THEN 2
                                     WHEN 'normal' THEN 1 ELSE 0 END DESC,
                          recall_count DESC, id
                 LIMIT ?3",
            )?
            .query_map(
                rusqlite::params![MemoryType::UserFact, MemoryType::Preference, TOLD_LIMIT],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?;
        ids.into_iter().map(|id| self.memory(id)).collect()
    }

    /// Unresolved hot threads, oldest first: they must come up until closed.
    fn hot_threads(&self) -> Result<Vec<Memory>> {
        let ids: Vec<i64> = self
            .conn
            .prepare(
                "SELECT id FROM memories
                 WHERE type = ?1 AND urgency = ?2 AND status = 'active' AND resolved_at IS NULL
                 ORDER BY id",
            )?
            .query_map(
                rusqlite::params![MemoryType::OpenThread, Urgency::Hot],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?;
        ids.into_iter().map(|id| self.memory(id)).collect()
    }

    fn session_turns(&self) -> Result<Vec<Turn>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, role, content FROM kept_turns
             WHERE session_id = (SELECT id FROM sessions WHERE ended_at IS NULL ORDER BY id DESC LIMIT 1)
             ORDER BY id",
        )?;
        let turns = stmt.query_map([], |r| {
            Ok(Turn {
                id: r.get(0)?,
                speaker: r.get(1)?,
                content: r.get(2)?,
            })
        })?;
        Ok(turns.collect::<rusqlite::Result<_>>()?)
    }
}

impl Fatigue {
    /// The step as a word diagnostics may record.
    pub fn word(self) -> &'static str {
        match self {
            Fatigue::Rested => "rested",
            Fatigue::Tired(_) => "tired",
            Fatigue::Sleepy => "sleepy",
        }
    }
}

/// How tired `session_tokens` of conversation make the companion, out of its
/// `allowance`.
pub fn fatigue(traits: &crate::soul::Traits, session_tokens: usize, allowance: usize) -> Fatigue {
    let fill = session_tokens as f64 / allowance.max(1) as f64;
    if fill >= traits.sleep_at {
        Fatigue::Sleepy
    } else if fill >= traits.tired_at {
        Fatigue::Tired((fill - traits.tired_at) / (traits.sleep_at - traits.tired_at))
    } else {
        Fatigue::Rested
    }
}

#[derive(Clone, Copy)]
struct Seen {
    session: i64,
    /// When you last spoke in it.
    since: i64,
}

struct Budget {
    total: usize,
    used: usize,
}

impl Budget {
    /// Spends the text's tokens if they fit.
    fn take(&mut self, text: &str) -> bool {
        let cost = estimate_tokens(text);
        let fits = self.used + cost <= self.total;
        if fits {
            self.used += cost;
        }
        fits
    }
}

impl Context {
    /// Parts 1–6 as one text, for the system prompt of a host that sends
    /// [`Context::turns`] as chat messages itself.
    pub fn render(&self) -> String {
        let mut out = vec![self.persona.clone()];
        out.extend(self.dream.clone());
        out.extend(self.lore.clone());
        out.extend(self.sections.iter().map(|(s, c)| render_section(*s, c)));
        if !self.told.is_empty() {
            let told: Vec<String> = self
                .told
                .iter()
                .map(|m| render_memory(m, self.today))
                .collect();
            out.push(format!(
                "What the person you're talking to has told you about themselves:\n{}",
                told.join("\n")
            ));
        }
        out.extend(self.mood.iter().map(render_mood));
        out.extend(self.turn_note.iter().map(|n| render_note(n)));
        if !self.hot_threads.is_empty() {
            let threads: Vec<String> = self
                .hot_threads
                .iter()
                .map(|m| render_memory(m, self.today))
                .collect();
            out.push(format!(
                "Unresolved, and it matters to you; one comes up when it fits, as a remark:\n{}",
                threads.join("\n")
            ));
        }
        if !self.memories.is_empty() {
            let memories: Vec<String> = self
                .memories
                .iter()
                .map(|r| render_memory(&r.memory, self.today))
                .collect();
            out.push(format!("What you remember:\n{}", memories.join("\n")));
        }
        // A dream doesn't tire the companion; it fades, then ends.
        match (self.fatigue, self.dreaming) {
            (_, true) if self.spent => out.push(crate::dream::WAKING_HINT.into()),
            (Fatigue::Sleepy, true) => out.push(crate::dream::FADING_HINT.into()),
            (Fatigue::Rested, _) | (Fatigue::Tired(_), true) => {}
            (Fatigue::Tired(_), false) => out.push(TIRED_HINT.into()),
            (Fatigue::Sleepy, false) => out.push(SLEEPY_HINT.into()),
        }
        if self.let_go {
            out.push(LET_GO_HINT.into());
        }
        out.join("\n\n")
    }
}

fn render_section(section: Section, content: &str) -> String {
    let title = match section {
        Section::AboutUser => "About the user",
        Section::Relationship => "Your relationship",
    };
    format!("## {title}\n{}", content.trim())
}

fn render_mood(m: &Mood) -> String {
    format!(
        "Your mood: valence {:+.1}, energy {:+.1}, warmth toward the user {:+.1}. Why: {}",
        m.valence, m.energy, m.warmth, m.cause
    )
}

fn render_note(note: &str) -> String {
    format!("Your note from last turn: {note}")
}

/// How long ago, in the words a person would use. Nothing for the last day:
/// what was kept tonight needs no date.
pub fn age(now: i64, then: i64) -> Option<String> {
    let days = (now - then) / (24 * 60 * 60 * 1000);
    let plural = |n: i64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    Some(match days {
        ..1 => return None,
        1 => "yesterday".into(),
        2..14 => plural(days, "day"),
        14..61 => plural(days / 7, "week"),
        61..730 => plural(days * 12 / 365, "month"),
        _ => plural(days / 365, "year"),
    })
}

/// The UTC calendar date of a timestamp in milliseconds, as `2026-03-09`.
pub fn date(ms: i64) -> String {
    // Days since the epoch to a civil date (Howard Hinnant's algorithm).
    let z = ms.div_euclid(24 * 60 * 60 * 1000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn render_memory(m: &Memory, now: Option<i64>) -> String {
    let mut line = match now.and_then(|now| age(now, m.occurred_at.unwrap_or(m.created_at))) {
        Some(age) => format!("- ({age}) {}", m.interpretation),
        None => format!("- {}", m.interpretation),
    };
    if m.dreamt {
        // What a dream left is shown without an age: it has no date.
        line = format!("- {}", m.interpretation);
    }
    match (m.level, m.dreamt) {
        (Level::Seared, true) => {
            line.push_str(" (you learned this in a dream, and it is burned into you)")
        }
        (Level::Seared, false) => line.push_str(" (this one is burned into you)"),
        _ => {}
    }
    if !m.facts.is_empty() {
        let facts: Vec<String> = m
            .facts
            .iter()
            .map(|(k, v)| format!("{k}: {}", v.as_str().map_or(v.to_string(), str::to_owned)))
            .collect();
        line.push_str(&format!(" [{}]", facts.join(", ")));
    }
    line
}
