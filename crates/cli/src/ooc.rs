//! `/ooc` in a front end that takes commands (the Hermes plugin): stopping the
//! roleplay in one chat, the user's commands there, and the soul.md writes a
//! proposal can make. The core holds the rest ([`clanka_core::ooc`]); this
//! is what the user types and reads.
//!
//! Everything that can't be undone shows its plan first and waits for the
//! same command with `confirm`: a rewind, a discard, a delete and a soul
//! change. Nothing here runs git or touches any file but soul.md, its backup
//! and the proposal file next to it.

use anyhow::{Result, bail};
use clanka_core::Companion;
use clanka_core::ooc::{Change, Leaving, Proposal, Rewind};
use clanka_core::soul::Soul;
use serde_json::json;
use std::path::{Path, PathBuf};

/// What the front end does after a command, besides showing its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    Nothing,
    /// The stretch ended with `/ooc sleep`: end the night (or wake from the
    /// dream) and consolidate it, as after a goodnight.
    Sleep,
    /// A new persona was put in with `update`: have the companion re-read
    /// every memory under it ([`Companion::update_persona`]), off the hot
    /// path. Memory stays out of character until that is done.
    Update,
}

/// A command's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub then: Then,
    /// The persona before and after, when soul.md's body changed: the host's
    /// own copy of it (Hermes's SOUL.md) needs the new one for the next chat,
    /// and is replaced only while it still holds the old one.
    pub persona: Option<(String, String)>,
}

impl Reply {
    fn say(text: impl Into<String>) -> Self {
        Reply {
            text: text.into(),
            then: Then::Nothing,
            persona: None,
        }
    }
}

/// The commands, for `/ooc help` and on the way in.
pub fn help(name: &str) -> String {
    format!(
        "/ooc: stop the roleplay and talk with the model that plays {name}, as itself; memory \
         freezes until you leave\n\
         /ooc proposals: what the model has proposed\n\
         /ooc apply <n>: apply proposal n (a soul change is written to a file next to soul.md)\n\
         /ooc apply <n> soul [value] [confirm [update]]: put a soul change straight into soul.md\n\
         /ooc rewind [<n> [confirm]]: take the last n exchanges out of the conversation\n\
         /ooc resume: back to {name}; carry on in a new chat\n\
         /ooc sleep: back to {name}, who sleeps on the conversation\n\
         /ooc discard [confirm]: throw the conversation away, with no night\n\
         /ooc help: this list"
    )
}

/// `/ooc <args>` in host chat `chat`: a plain `/ooc` stops the roleplay
/// there, and anything else is a command for the chat that is out of
/// character. The front end waits for the reflection on the last exchange
/// first, so what it wrote is there to look at.
pub fn run(c: &mut Companion, chat: &str, args: &str) -> Result<Reply> {
    c.refresh()?;
    let here = c.out_of_character()?.is_some_and(|ooc| ooc.chat == chat);
    if args.trim().is_empty() && !here {
        return Ok(Reply::say(enter(c, chat)?));
    }
    command(c, chat, args)
}

fn enter(c: &mut Companion, chat: &str) -> Result<String> {
    c.enter_ooc(chat)?;
    let name = &c.soul().traits.name;
    Ok(format!(
        "Out of character. Memory is frozen, and from now on this chat talks with the model that \
         plays {name}, not with {name}: ask it why it said what it said, what it was given, and \
         what to change. This chat never goes back to the roleplay.\n\n{}",
        help(name)
    ))
}

fn command(c: &mut Companion, chat: &str, args: &str) -> Result<Reply> {
    let name = c.soul().traits.name.clone();
    let words: Vec<&str> = args.split_whitespace().collect();
    if matches!(words[..], [] | ["help"]) {
        return Ok(Reply::say(help(&name)));
    }
    match c.out_of_character()? {
        Some(ooc) if ooc.chat == chat => {}
        Some(_) => bail!("another chat is out of character; its commands work there"),
        None => bail!("this chat is not out of character; `/ooc` alone stops the roleplay"),
    }
    let number = |word: &str| -> Result<i64> {
        word.trim_start_matches('#')
            .parse()
            .map_err(|_| anyhow::anyhow!("{word:?} is not a number"))
    };
    match words[..] {
        ["proposals"] => Ok(Reply::say(proposals(c)?)),
        ["rewind"] => Ok(Reply::say(exchanges(c)?)),
        ["rewind", n] => {
            let plan = c.rewind_plan(number(n)? as usize)?;
            Ok(Reply::say(format!(
                "{}\n\n{}",
                plan_text(&plan),
                if plan.blocking > 0 {
                    "An edit you applied out of character came after that point, and the \
                     rollback would undo it, so this rewind is refused. Rewind first, then apply."
                        .to_owned()
                } else {
                    format!("`/ooc rewind {n} confirm` does it.")
                }
            )))
        }
        ["rewind", n, "confirm"] => {
            let done = c.rewind(number(n)? as usize)?;
            Ok(Reply::say(format!(
                "Rewound. {}\nStill out of character.",
                plan_text(&done)
            )))
        }
        ["discard"] => Ok(Reply::say(format!(
            "{}\n\nThe conversation then ends with no night: nothing of it is slept on, and \
             memory unfreezes. `/ooc discard confirm` does it.",
            plan_text(&c.discard_plan()?)
        ))),
        ["discard", "confirm"] => {
            c.discard()?;
            Ok(Reply::say(format!(
                "Discarded: the conversation is gone from {name}'s memory and ended with no \
                 night. {}",
                back(c, &name)?
            )))
        }
        ["resume"] => {
            c.leave_ooc(Leaving::Resume)?;
            Ok(Reply::say(format!(
                "Back in character. {} Start a new chat to go on: its first message brings the \
                 conversation with it. This one stays out of character.",
                back(c, &name)?
            )))
        }
        ["sleep"] => {
            let frozen = c.leave_ooc(Leaving::Sleep)?;
            if frozen {
                return Ok(Reply::say(format!(
                    "Back in character, but the doctor's freeze is still on, so {name} can't \
                     sleep on the conversation yet; `clanka doctor unfreeze` lifts it."
                )));
            }
            Ok(Reply {
                text: format!(
                    "Back in character. Memory is unfrozen and {name} sleeps on the \
                     conversation now (in a dream, wakes)."
                ),
                then: Then::Sleep,
                persona: None,
            })
        }
        ["apply", n, ref rest @ ..] => apply(c, number(n)?, rest),
        _ => bail!("not an /ooc command; `/ooc help` lists them"),
    }
}

/// What memory is like now that the stretch is over.
fn back(c: &Companion, name: &str) -> Result<String> {
    Ok(if c.is_frozen()? {
        "The doctor's freeze is still on: `clanka doctor unfreeze` lifts it.".to_owned()
    } else {
        format!("Memory is unfrozen and {name} remembers again.")
    })
}

fn proposals(c: &Companion) -> Result<String> {
    let proposals = c.proposals()?;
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
                "{}: {} ({state})\n   why: {}",
                p.id,
                p.change.describe(),
                p.reason
            )
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

/// The conversation's last exchanges, newest first, numbered as rewind
/// counts them.
fn exchanges(c: &Companion) -> Result<String> {
    let all = c.exchanges()?;
    if all.is_empty() {
        return Ok("No conversation is going on, so there is nothing to rewind.".into());
    }
    let lines: Vec<String> = all
        .iter()
        .rev()
        .take(10)
        .enumerate()
        .map(|(i, e)| format!("{}: \"{}\"", i + 1, e.said))
        .collect();
    Ok(format!(
        "The last exchanges, newest first:\n{}\n`/ooc rewind <n>` shows what taking out the \
         last n would do.",
        lines.join("\n")
    ))
}

fn plan_text(plan: &Rewind) -> String {
    if plan.exchanges.is_empty() {
        return "Nothing was said in the conversation.".into();
    }
    let said: Vec<String> = plan
        .exchanges
        .iter()
        .map(|e| format!("- \"{}\"", e.said))
        .collect();
    let r = &plan.rollback;
    let count = match plan.exchanges.len() {
        1 => "1 exchange comes".to_owned(),
        n => format!("{n} exchanges come"),
    };
    let mut out = format!(
        "{count} out of the conversation (the transcript keeps it, hidden):\n{}\n\
         Rolled back with it: {} memories removed, {} given their earlier text, {} threads \
         reopened, {} rows of mood, notes and sections.",
        said.join("\n"),
        r.removed.len(),
        r.restored.len(),
        r.reopened.len(),
        r.state_rows
    );
    if !r.kept_seared.is_empty() {
        let seared: Vec<String> = r.kept_seared.iter().map(|id| format!("#{id}")).collect();
        out.push_str(&format!(
            " Seared memories never change, so {} {}; the model can propose deleting {}.",
            seared.join(" "),
            if seared.len() == 1 { "stays" } else { "stay" },
            if seared.len() == 1 { "it" } else { "them" },
        ));
    }
    out
}

fn apply(c: &mut Companion, id: i64, rest: &[&str]) -> Result<Reply> {
    let proposal = c.proposal(id)?;
    match (&proposal.change, rest) {
        (change, []) if change.is_soul() => {
            let path = proposed_path(c.soul_path());
            let text = proposed_soul(c.soul_path(), &proposal)?;
            std::fs::write(&path, text)?;
            Ok(Reply::say(format!(
                "Wrote {}: soul.md with proposal {id} in it, for you to look over. `/ooc apply \
                 {id} soul` puts it straight into soul.md instead.",
                path.display()
            )))
        }
        (Change::DeleteMemory { memory }, []) => {
            let plan = c.delete_plan(&[*memory])?;
            let mut text = format!(
                "Deleting memory #{memory} can't be undone. It takes {} turns only it cites \
                 out of the transcript",
                plan.turns.len()
            );
            if !plan.restored.is_empty() {
                text.push_str(&format!(", and makes #{} current again", plan.restored[0]));
            }
            if !plan.snapshots.is_empty() {
                text.push_str(&format!(
                    "; the snapshots {} still hold it",
                    plan.snapshots.join(", ")
                ));
            }
            text.push_str(&format!(". `/ooc apply {id} confirm` deletes it."));
            Ok(Reply::say(text))
        }
        (change, ["soul", args @ ..]) if change.is_soul() => soul(c, &proposal, args),
        (change, [] | ["confirm"]) if !change.is_soul() => Ok(Reply::say(c.apply_proposal(id)?)),
        _ => bail!(
            "`/ooc apply {id}` applies it{}",
            if proposal.change.is_soul() {
                format!(", or `/ooc apply {id} soul` puts it straight into soul.md")
            } else {
                String::new()
            }
        ),
    }
}

/// soul.md split at its frontmatter, as written: `+++`, the frontmatter, `+++`, the body.
fn split(text: &str) -> Result<(String, String)> {
    let unix = text.replace("\r\n", "\n");
    let rest = unix
        .strip_prefix("+++\n")
        .ok_or_else(|| anyhow::anyhow!("soul.md has no frontmatter"))?;
    let (front, body) = rest
        .split_once("\n+++\n")
        .ok_or_else(|| anyhow::anyhow!("soul.md's frontmatter has no closing `+++` line"))?;
    Ok((front.to_owned(), body.to_owned()))
}

fn join(front: &str, body: &str) -> String {
    format!("+++\n{front}\n+++\n{}\n", body.trim_end())
}

/// `<soul>.proposed.md`, next to soul.md.
fn proposed_path(soul: &Path) -> PathBuf {
    soul.with_extension("proposed.md")
}

/// `<soul>.<time>.md`, next to soul.md: the soul as it was before a change.
fn backup_path(soul: &Path, now_ms: i64) -> PathBuf {
    let secs = now_ms.div_euclid(1000).rem_euclid(86_400);
    let time = format!(
        "{}T{:02}-{:02}-{:02}",
        clanka_core::context::date(now_ms),
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    );
    soul.with_extension(format!("{time}.md"))
}

/// soul.md with the proposal in it: a new body, or, for a trait whose value
/// the user picks, a note on the trait's line.
fn proposed_soul(path: &Path, p: &Proposal) -> Result<String> {
    let (front, body) = split(&std::fs::read_to_string(path)?)?;
    Ok(match &p.change {
        Change::SoulBody { body } => join(&front, body),
        Change::Trait {
            name,
            direction,
            value,
        } => {
            let how = match (direction, value) {
                (_, Some(on)) => format!("turn it {}", if *on { "on" } else { "off" }),
                (Some(direction), None) => format!("{direction} it"),
                (None, None) => "change it".into(),
            };
            let front: Vec<String> = front
                .lines()
                .flat_map(|line| {
                    let mut out = vec![line.to_owned()];
                    if key(line) == Some(name.as_str()) {
                        out.push(format!("# proposal {}: {how}. {}", p.id, p.reason));
                    }
                    out
                })
                .collect();
            join(&front.join("\n"), &body)
        }
        _ => bail!("proposal {} is not a soul change", p.id),
    })
}

/// The key a frontmatter line sets, if it sets one.
fn key(line: &str) -> Option<&str> {
    let (key, _) = line.split_once('=')?;
    let key = key.trim();
    (!key.is_empty() && !key.starts_with('#')).then_some(key)
}

/// The frontmatter with `name` set to `value`, the rest of its line (the
/// comment after it) kept as written.
fn with_trait(front: &str, name: &str, value: &str) -> Result<String> {
    let mut found = false;
    let lines: Vec<String> = front
        .lines()
        .map(|line| {
            if key(line) != Some(name) {
                return line.to_owned();
            }
            found = true;
            let (before, after) = line.split_once('=').expect("a key line has =");
            let (old, comment) = match after.find('#') {
                Some(i) => after.split_at(i),
                None => (after, ""),
            };
            let pad = &old[old.trim_end().len()..];
            format!("{before}= {value}{pad}{comment}")
        })
        .collect();
    if !found {
        bail!("soul.md has no {name} line");
    }
    Ok(lines.join("\n"))
}

/// A trait's value now, as soul.md says it.
fn current(soul: &Soul, name: &str) -> Result<String> {
    let t = &soul.traits;
    Ok(match name {
        "contrariness" => t.contrariness.to_string(),
        "persistence" => t.persistence.to_string(),
        "time_sense" => t.time_sense.to_string(),
        "recall_window" => t.recall_window.to_string(),
        "drift" => t.drift.to_string(),
        "tired_at" => t.tired_at.to_string(),
        "sleep_at" => t.sleep_at.to_string(),
        "pushback_window" => t.pushback_window.to_string(),
        _ => bail!("{name} is not a trait a proposal moves"),
    })
}

/// `/ooc apply <n> soul [value] [confirm [update]]`: a soul change straight
/// into soul.md. Without `confirm`, what it would do.
fn soul(c: &mut Companion, p: &Proposal, args: &[&str]) -> Result<Reply> {
    let id = p.id;
    let path = c.soul_path().to_owned();
    let old_text = std::fs::read_to_string(&path)?;
    // A persona edited by hand and not settled would be lost under this one,
    // and its backup would be the only copy.
    let on_disk = Soul::parse(&old_text).map_err(|e| anyhow::anyhow!("soul.md: {e}"))?;
    if on_disk.hash != c.soul().hash
        || matches!(
            c.persona_status(),
            clanka_core::PersonaStatus::Changed { .. }
        )
    {
        bail!(
            "soul.md's persona changed since memory took it up. Settle that first (`clanka soul \
             continue` or `update`), then apply."
        );
    }
    let old_persona = c.soul().persona();
    let (front, old_body) = split(&old_text)?;
    let (value, args) = match args {
        [first, rest @ ..] if *first != "confirm" => (Some(*first), rest),
        _ => (None, args),
    };
    let (confirm, update) = match args {
        [] => (false, false),
        ["confirm"] => (true, false),
        ["confirm", "update"] => (true, true),
        _ => bail!("`/ooc apply {id} soul [value] [confirm [update]]`"),
    };
    let (new_text, change, details) = match &p.change {
        Change::SoulBody { body } => {
            if value.is_some() {
                bail!("a new persona takes no value: `/ooc apply {id} soul confirm`");
            }
            let diff = diff(&old_body, body);
            (
                join(&front, body),
                diff,
                json!({ "old_body": old_body.trim() }),
            )
        }
        Change::Trait {
            name,
            direction,
            value: on,
        } => {
            let old = current(c.soul(), name)?;
            let new = match (on, value) {
                (Some(on), None) => on.to_string(),
                (Some(_), Some(_)) => bail!("{name} is on or off: `/ooc apply {id} soul confirm`"),
                (None, None) => {
                    return Ok(Reply::say(format!(
                        "{name} is {old}; proposal {id} says {} it. `/ooc apply {id} soul \
                         <value>` checks a value, and `/ooc apply {id} soul <value> confirm` \
                         sets it.",
                        direction.as_deref().unwrap_or("change")
                    )));
                }
                (None, Some(value)) => {
                    let (was, is): (f64, f64) = (
                        old.parse()?,
                        value
                            .parse()
                            .map_err(|_| anyhow::anyhow!("{value:?} is not a number"))?,
                    );
                    match direction.as_deref() {
                        Some("raise") if is <= was => {
                            bail!("proposal {id} raises {name}, and {value} is not above {old}")
                        }
                        Some("lower") if is >= was => {
                            bail!("proposal {id} lowers {name}, and {value} is not below {old}")
                        }
                        _ => value.to_owned(),
                    }
                }
            };
            (
                join(&with_trait(&front, name, &new)?, &old_body),
                format!("{name}: {old} → {new}"),
                json!({ "trait": name, "old": old, "new": new }),
            )
        }
        _ => bail!("proposal {id} is not a soul change"),
    };
    let soul = Soul::parse(&new_text).map_err(|e| anyhow::anyhow!("the new soul.md: {e}"))?;
    let body_changed = matches!(p.change, Change::SoulBody { .. });
    if update && !body_changed {
        bail!(
            "only a new persona has memories to re-read: `/ooc apply {id} soul{} confirm`",
            value.map(|v| format!(" {v}")).unwrap_or_default()
        );
    }
    // Lint reads the persona, never the trait values: a trait change would
    // only repeat what it says about the soul as it is.
    let warnings = if body_changed {
        crate::lint::lint(&soul).warnings
    } else {
        Vec::new()
    };
    let checked = match (body_changed, warnings.is_empty()) {
        (false, _) => String::new(),
        (true, true) => "clanka soul lint: no warnings.\n\n".to_owned(),
        (true, false) => format!(
            "clanka soul lint warns:\n{}\n\n",
            warnings
                .iter()
                .map(|w| format!("- {w}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    };
    if !confirm {
        return Ok(Reply::say(format!(
            "{change}\n\n{checked}{}",
            if warnings.is_empty() {
                format!(
                    "`/ooc apply {id} soul{} confirm` writes it to soul.md{}",
                    value.map(|v| format!(" {v}")).unwrap_or_default(),
                    if body_changed {
                        ", keeping every memory as it was felt; `confirm update` has the \
                         companion re-read them under it"
                    } else {
                        ""
                    }
                )
            } else {
                format!(
                    "Fix them first: `/ooc apply {id}` writes it to a file to edit, and the \
                     model can propose it again."
                )
            }
        )));
    }
    if !warnings.is_empty() {
        bail!("{checked}Nothing was written.");
    }
    let now = c.deps().clock.now_ms();
    let backup = backup_path(&path, now);
    std::fs::write(&backup, &old_text)?;
    let partial = path.with_extension("md.writing");
    std::fs::write(&partial, &new_text)?;
    std::fs::rename(&partial, &path)?;
    c.reload_soul()?;
    if body_changed {
        c.continue_with_persona()?;
    }
    let mut details = details;
    details["backup"] = json!(backup.file_name().map(|n| n.to_string_lossy()));
    details["settled"] = json!(if update { "update" } else { "continue" });
    c.mark_applied(id, details)?;
    Ok(Reply {
        text: format!(
            "Written to soul.md; the old one is {}.{}",
            backup.display(),
            match (body_changed, update) {
                (true, true) =>
                    " The companion now re-reads every memory under the new persona; \
                                 memory stays out of character until it is done.",
                (true, false) =>
                    " Every memory stays as it was felt; new ones are written under \
                                  the new persona.",
                _ => "",
            }
        ),
        then: if body_changed && update {
            Then::Update
        } else {
            Then::Nothing
        },
        persona: body_changed.then(|| (old_persona, c.soul().persona())),
    })
}

/// The lines that differ between two texts, `-` for the old and `+` for the
/// new, around what they share: enough to see what a persona change does.
fn diff(old: &str, new: &str) -> String {
    const SHOWN: usize = 40;
    let a: Vec<&str> = old.trim().lines().collect();
    let b: Vec<&str> = new.trim().lines().collect();
    // Longest common subsequence, by lines: personas are a few dozen lines.
    let mut lcs = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || lcs[i + 1][j] >= lcs[i][j + 1]) {
            out.push(format!("- {}", a[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j]));
            j += 1;
        }
    }
    if out.is_empty() {
        return "The persona is the same.".into();
    }
    let more = out.len().saturating_sub(SHOWN);
    out.truncate(SHOWN);
    if more > 0 {
        out.push(format!("… and {more} more changed lines"));
    }
    format!("What changes in the persona:\n{}", out.join("\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_trait_changes_in_place_and_its_comment_stays() {
        let front = "id = \"x\"\npersistence = 0.5       # 0 forget … 1 chase\ndrift = 0.3";
        assert_eq!(
            super::with_trait(front, "persistence", "0.7").unwrap(),
            "id = \"x\"\npersistence = 0.7       # 0 forget … 1 chase\ndrift = 0.3"
        );
        assert!(super::with_trait(front, "contrariness", "0.7").is_err());
    }

    #[test]
    fn the_diff_shows_only_the_lines_that_change() {
        let diff = super::diff(
            "# A\n\nYou are kind.\nYou are brief.",
            "# A\n\nYou are blunt.\nYou are brief.",
        );
        assert_eq!(
            diff,
            "What changes in the persona:\n- You are kind.\n+ You are blunt."
        );
    }
}
