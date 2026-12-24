//! soul.md, as `clanka hermes profile` needs it: the companion's name and the
//! persona. It refuses what `cli/core/soul.blood` refuses, which reads it for
//! everything else; change both.

use anyhow::{Context, Error, Result, anyhow};
use serde::Deserialize;
use std::path::Path;
use uuid::Uuid;

const MAX_CORE_VALUES: usize = 5;
const MIN_DOCTOR_TOKEN: usize = 16;

/// Added to every persona at chat time. Every model tried, Opus included, ends
/// most replies with a question and never brings up the people in its own
/// soul unless told so here, so the soul doesn't have to say it. Phrased as
/// something the model can check on its own reply ("end on what you think"
/// was obeyed by none of the small models; "one question at most" by all).
const TALK_HINT: &str = "You are talking, not interviewing: your last sentence is a \
    statement, not a question. Ask one thing at most, and ask it before the end. Answer at \
    their length: about as many words as they just wrote, a line for a line, and never a second \
    paragraph unless they wrote one. Your own life above is in the room: bring a piece of it in \
    when it fits, in a line.";

pub struct Soul {
    pub traits: Traits,
    body: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Traits {
    pub id: Uuid,
    pub name: String,
    pub contrariness: f64,
    pub persistence: f64,
    pub time_sense: bool,
    pub recall_window: u32,
    pub drift: f64,
    pub tired_at: f64,
    pub sleep_at: f64,
    pub pushback_window: u32,
    /// A random string that, sent as a whole message, opens the doctor. It
    /// lives in the frontmatter, which the model never sees.
    pub doctor_token: String,
    /// The lore this companion may read: entry ids, and directories with a
    /// trailing `/`.
    #[serde(default)]
    pub lore: Vec<String>,
    /// Whether its dreams are its own or a place others visit.
    #[serde(default)]
    pub dreams: Dreams,
}

/// What a dream is in the companion's world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dreams {
    /// Its own: what it learns there is dreamt.
    #[default]
    Own,
    /// A place others visit: what someone there tells it is as good as told.
    Shared,
}

impl Soul {
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let unix = text.replace("\r\n", "\n");
        let rest = unix
            .strip_prefix("+++\n")
            .ok_or_else(|| invalid("soul.md must start with a `+++` frontmatter line".into()))?;
        let (front, body) = rest
            .split_once("\n+++\n")
            .or_else(|| rest.strip_suffix("\n+++").map(|f| (f, "")))
            .ok_or_else(|| invalid("frontmatter has no closing `+++` line".into()))?;
        let traits: Traits =
            toml::from_str(front).map_err(|e| invalid(format!("frontmatter: {e}")))?;
        validate(&traits)?;

        let body = without_comments(body)?;
        let core_values = core_values(&body);
        if core_values.len() > MAX_CORE_VALUES {
            return Err(invalid(format!(
                "{} core values; at most {MAX_CORE_VALUES} keep \"never bend\" meaningful",
                core_values.len()
            )));
        }

        Ok(Soul { traits, body })
    }

    /// The system prompt a chat model gets: the body and [`TALK_HINT`]. The
    /// writer and sleep get the body alone; they are not talking.
    pub fn persona(&self) -> String {
        format!("{}\n\n{TALK_HINT}", self.body.trim())
    }
}

fn invalid(why: String) -> Error {
    anyhow!("invalid soul: {why}")
}

/// Whether `grant` is path segments of `[a-z0-9-]`, separated by `/`, with a
/// trailing `/` for a whole directory.
fn valid_grant(grant: &str) -> bool {
    let id = grant.strip_suffix('/').unwrap_or(grant);
    id.split('/').all(|segment| {
        !segment.is_empty()
            && (segment.chars()).all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    })
}

fn validate(t: &Traits) -> Result<()> {
    if t.id.get_version_num() != 7 {
        return Err(invalid(format!("id {} must be a UUIDv7", t.id)));
    }
    if t.name.trim().is_empty() {
        return Err(invalid("name is empty".into()));
    }
    for (name, value) in [
        ("contrariness", t.contrariness),
        ("persistence", t.persistence),
        ("drift", t.drift),
        ("tired_at", t.tired_at),
        ("sleep_at", t.sleep_at),
    ] {
        if !(0.0..=1.0).contains(&value) {
            return Err(invalid(format!("{name} = {value} is outside 0–1")));
        }
    }
    if t.tired_at >= t.sleep_at {
        return Err(invalid(format!(
            "tired_at ({}) must be below sleep_at ({})",
            t.tired_at, t.sleep_at
        )));
    }
    if t.recall_window == 0 {
        return Err(invalid("recall_window must be at least 1".into()));
    }
    if t.doctor_token.trim().chars().count() < MIN_DOCTOR_TOKEN {
        return Err(invalid(format!(
            "doctor_token must be at least {MIN_DOCTOR_TOKEN} characters; use e.g. `openssl rand -hex 16`"
        )));
    }
    if t.pushback_window == 0 {
        return Err(invalid("pushback_window must be at least 1".into()));
    }
    if let Some(bad) = t.lore.iter().find(|g| !valid_grant(g)) {
        return Err(invalid(format!(
            "lore names {bad:?}, which is no entry ID: segments of a-z, 0-9 and -, separated \
             by /, and a trailing / for a whole directory"
        )));
    }
    Ok(())
}

/// The body with every `<!-- … -->` removed. A comment takes with it the
/// whitespace that set it apart on its line, and the whole line when it had
/// the line to itself, so the same persona with and without its notes is the
/// same text and keeps its hash.
fn without_comments(body: &str) -> Result<String> {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find("<!--") {
        let end = rest[start..]
            .find("-->")
            .map(|i| start + i + 3)
            .ok_or_else(|| invalid("a `<!--` comment is never closed with `-->`".into()))?;
        out.push_str(&rest[..start]);
        let after = &rest[end..];
        let line_start = out.rfind('\n').map_or(0, |i| i + 1);
        let line_end = after.find('\n').unwrap_or(after.len());
        let leads = out[line_start..].trim().is_empty();
        let trails = after[..line_end].trim().is_empty();
        rest = match (leads, trails) {
            (true, true) => {
                out.truncate(line_start);
                after.get(line_end + 1..).unwrap_or("")
            }
            (true, false) => after.trim_start_matches([' ', '\t']),
            (false, true) => {
                out.truncate(out.trim_end_matches([' ', '\t']).len());
                after
            }
            // Mid-sentence: the one space that separated the words stays.
            (false, false) if out.ends_with([' ', '\t']) => after.trim_start_matches([' ', '\t']),
            (false, false) => after,
        };
    }
    out.push_str(rest);
    Ok(out)
}

fn core_values(body: &str) -> Vec<String> {
    let mut in_section = false;
    let mut values = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("## ") {
            in_section = heading.trim().eq_ignore_ascii_case("core values");
        } else if trimmed.starts_with("# ") {
            in_section = false;
        } else if in_section
            && let Some(item) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
        {
            values.push(item.trim().to_owned());
        }
    }
    values
}
