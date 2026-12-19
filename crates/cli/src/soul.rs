//! `clanka init` and `clanka soul`: writing a soul.md, checking it and settling a
//! changed persona.

use crate::actions::{self, Round};
use anyhow::{Context, Result, bail};
use clanka::setup::{self, Config, Paths, SharedEmbedder};
use clanka::status;
use clanka::ui;
use clanka_core::soul::Soul;
use clanka_protocol::RpcError;
use clanka_protocol::model::Lint;
use std::path::{Path, PathBuf};

/// The persona choices open the companion as the doctor does, without the
/// refusal `open_pair` gives a changed persona: settling that is their job.
pub fn persona_continue(paths: &Paths, soul: &Path) -> Result<()> {
    let mut companion = setup::open(paths, soul, SharedEmbedder::load(paths)?, None)?;
    if !actions::persona_continue(&mut companion)?.changed {
        clanka::ui::print(&format!(
            "{}: the persona has not changed; nothing to do.",
            soul.display()
        ));
        return Ok(());
    }
    clanka::ui::success(&format!(
        "Continued {} under its new persona; its memories stay as they were felt. \
         Anything that has it open takes up the new persona on its next turn.",
        soul.display()
    ));
    Ok(())
}

pub fn persona_update(paths: &Paths, soul: &Path) -> Result<()> {
    let config = Config::load(paths)?;
    let Some(model) = &config.model_of(soul)? else {
        bail!(
            "no companion model configured to re-read the memories; add a [model] section to {}, \
             or use `clanka soul continue`",
            paths.config_file().display()
        );
    };
    let mut companion = setup::open(paths, soul, SharedEmbedder::load(paths)?, Some(model))?;
    let mut started = false;
    let updated = actions::persona_update(&mut companion, &mut |done, of| {
        if !started {
            started = true;
            status::phase("Re-reading memories");
            status::session().count("model call");
        }
        status::progress(done, of);
    })?;
    status::quiet();
    if !updated.changed {
        clanka::ui::print(&format!(
            "{}: the persona has not changed; nothing to do.",
            soul.display()
        ));
        return Ok(());
    }
    let (rewritten, calls) = (updated.rewritten, updated.model_calls);
    clanka::ui::success(&format!(
        "Updated {}: {rewritten} memories re-read under the new persona in {calls} model \
         calls. Anything that has it open takes up the new persona on its next turn.",
        soul.display()
    ));
    status::summary(&format!(
        "{rewritten} memories re-read under the new persona"
    ));
    if updated.frozen {
        clanka::ui::print(&format!(
            "It is still frozen, as it was before; run `clanka doctor unfreeze {}` when ready.",
            soul.display()
        ));
    }
    Ok(())
}

pub fn fork(paths: &Paths, soul: &Path) -> Result<()> {
    let mut companion = setup::open(paths, soul, SharedEmbedder::load(paths)?, None)?;
    let forked = actions::fork(paths, &mut companion)?;
    clanka::ui::success(&format!(
        "Forked {}: {} is archived and read-only, and the soul.md now starts {} with no \
         memories. Restart anything that has it open.",
        soul.display(),
        forked.archived,
        forked.id
    ));
    Ok(())
}

/// The soul.md text with its frontmatter `id` changed, and nothing else.
pub(crate) fn with_id(text: &str, old: uuid::Uuid, new: uuid::Uuid) -> Result<String> {
    let end = text
        .get(4..)
        .and_then(|rest| rest.find("\n+++"))
        .map(|i| i + 4)
        .context("the soul.md has no closing `+++` frontmatter line")?;
    let (front, body) = text.split_at(end);
    let old = old.to_string();
    if front.matches(&old).count() != 1 {
        bail!("can't find the soul.md's id once in its frontmatter; change it by hand");
    }
    let forked = format!("{}{body}", front.replacen(&old, &new.to_string(), 1));
    if Soul::parse(&forked)?.traits.id != new {
        bail!("rewriting the soul.md's id didn't take; change it by hand");
    }
    Ok(forked)
}

/// A new companion's soul.md: fresh frontmatter on a persona body, refused
/// when the two make no soul.md. Answers its ID and text; writes nothing.
pub fn new_soul(name: &str, body: &str) -> Result<(uuid::Uuid, String)> {
    let id = uuid::Uuid::now_v7();
    let text = soul_text(id, name, &setup::random_hex(16), body);
    // The refusal as context: the CLI prints the parse error under it.
    Soul::parse(&text)
        .map_err(anyhow::Error::from)
        .context(RpcError::new(
            RpcError::REFUSED,
            "the persona body does not make a valid soul.md",
        ))?;
    Ok((id, text))
}

/// Makes the companion [`new_soul`] wrote: its database key, then its
/// soul.md. The embedding model is the caller's to make sure of first.
pub fn create(paths: &Paths, id: uuid::Uuid, text: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(&paths.souls)?;
    let soul = paths.souls.join(format!("{id}.md"));
    let config = Config::load(paths)?;
    setup::Keys::new(paths, &config).store(id, &setup::random_hex(32))?;
    std::fs::write(&soul, text).with_context(|| format!("writing {}", soul.display()))?;
    Ok(soul)
}

/// The soul-writing guide: the `clanka-soul-writer` skill without its
/// frontmatter and without its last section, the interview an agent holds with
/// a person, which a writer given a brief cannot hold.
pub fn guide() -> &'static str {
    const SKILL: &str = include_str!("../../../skills/clanka-soul-writer/SKILL.md");
    let body = SKILL
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map_or(SKILL, |(_, body)| body);
    body.split_once("\n## Making a companion with a person\n")
        .map_or(body, |(guide, _)| guide)
        .trim()
}

/// `clanka soul draft`: the model or the `--writer` command writes the body,
/// and the companion it becomes is created.
pub fn draft(
    paths: &Paths,
    name: &str,
    brief: &str,
    rounds: usize,
    writer: Option<&str>,
) -> Result<()> {
    let mut model = || crate::download_model(paths).map(drop);
    let mut started = false;
    let drafted = actions::draft(
        paths,
        name,
        brief,
        rounds,
        writer,
        &mut model,
        &mut |round| {
            if !std::mem::replace(&mut started, true) {
                status::phase(&format!("Drafting {name}"));
                if writer.is_some() {
                    // The writer command has the terminal: what it shows is its own.
                    status::quiet();
                }
            }
            match round {
                Round::Writing { round, of } => {
                    status::detail(&format!("round {round} of at most {of}"));
                }
                Round::Written {
                    round,
                    words,
                    warnings,
                } => clanka::ui::note(&format!(
                    "round {round}: {words} words, {warnings} warnings"
                )),
            }
            Ok(())
        },
    )?;
    status::quiet();
    let soul = PathBuf::from(&drafted.soul);
    clanka::ui::success(&format!("Created {name} ({}).", drafted.id));
    status::summary(&format!("Created {name}"));
    clanka::ui::print_lines(&lint_text(
        &drafted.lint,
        &soul,
        clanka::ui::lines(clanka::ui::look().out),
    ));
    clanka::ui::print(&format!(
        "Read it before anyone talks to it: {}",
        soul.display()
    ));
    Ok(())
}

/// Lints a drafted body as the soul it would become. The placeholder id must
/// pass the same checks as a real one, or every round reports a warning the
/// writer can't fix.
pub(crate) fn lint_draft(name: &str, body: &str) -> Lint {
    let text = soul_text(uuid::Uuid::now_v7(), name, &"0".repeat(32), body);
    match Soul::parse(&text) {
        Ok(soul) => lint(&soul),
        Err(e) => Lint {
            valid: false,
            core_values: 0,
            chat_tokens: 0,
            memory_tokens: 0,
            warnings: vec![format!("not a valid soul.md: {e}")],
            notes: Vec::new(),
        },
    }
}

/// A command line the user wrote, run through their shell as written: `sh -c`
/// on Unix, `cmd /S /C` on Windows, which takes the line between the outer
/// quotes as it is.
pub(crate) fn shell(line: &str) -> std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("cmd");
        command.raw_arg("/S /C").raw_arg(format!("\"{line}\""));
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = std::process::Command::new("sh");
        command.arg("-c").arg(line);
        command
    }
}

/// Runs a `--writer` command with the whole request as one prompt on stdin: the
/// system prompt, then each message, a later round's draft marked as such. What
/// it prints is the reply.
pub(crate) fn write_through(
    command: &str,
    request: &clanka_core::deps::LlmRequest,
) -> Result<String> {
    use clanka_core::deps::Role;
    use std::io::Write;
    use std::process::Stdio;
    let mut prompt = request.system.clone();
    for m in &request.messages {
        prompt.push_str("\n\n");
        if m.role == Role::Assistant {
            prompt.push_str("Your previous draft:\n\n");
        }
        prompt.push_str(&m.content);
    }
    let mut child = shell(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting the writer command {command:?}"))?;
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(prompt.as_bytes())?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!("the writer command {command:?} failed ({})", out.status);
    }
    let text = String::from_utf8(out.stdout).context("the writer command printed invalid UTF-8")?;
    if text.trim().is_empty() {
        bail!("the writer command {command:?} printed nothing");
    }
    Ok(text)
}

/// A model's reply without a Markdown code fence around it, if it added one.
pub(crate) fn unfenced(text: &str) -> String {
    let text = text.trim();
    match text.strip_prefix("```") {
        Some(rest) => {
            let rest = rest.split_once('\n').map_or("", |(_, r)| r);
            rest.strip_suffix("```").unwrap_or(rest).trim().to_owned()
        }
        None => text.to_owned(),
    }
}

/// A whole soul.md: frontmatter for `id`, `name` and `token` over `body`.
pub(crate) fn soul_text(id: uuid::Uuid, name: &str, token: &str, body: &str) -> String {
    // As TOML writes it: a quote or backslash in a name would otherwise break
    // the frontmatter, or add a key to it.
    let name = toml::Value::String(name.to_owned());
    format!(
        r#"+++
id = "{id}"
name = {name}
contrariness = 0.5      # 0–1: how often the companion pushes back
persistence = 0.5       # 0 forget and forgive … 1 chase and resolve
time_sense = true       # time away affects mood
recall_window = 2       # user messages used to search memory
drift = 0.3             # 0–1: how much memories blur in sleep
tired_at = 0.7          # share of the session budget where tiredness starts
sleep_at = 0.9          # share where the companion asks to sleep
pushback_window = 20    # turns the pushback budget is counted over
# Send this as a whole message to freeze memory for the doctor. Never shown to the model.
doctor_token = "{token}"
+++
{}
"#,
        body.trim_end()
    )
}

#[cfg(test)]
fn soul_template(id: uuid::Uuid, name: &str, token: &str) -> String {
    soul_text(id, name, token, &template_body(name))
}

/// The commented template a new soul.md starts from.
pub fn template_body(name: &str) -> String {
    format!(
        r#"# {name}

<!-- Everything below that is not in a comment like this one is {name}: the chat
model reads it every turn, and {name} reads it again when deciding what to
remember, so it shapes what gets kept as much as how {name} talks. Comments are
dropped before any of that, so leave yourself as many notes as you like.
Replace every TODO; `clanka soul lint` points out the ones left. Aim for about
400 words: a small model follows a short, concrete persona better than a long
one. -->

<!-- Who {name} is, in second person. Age, look, situation, and one or two
things that have nothing to do with the user. Three or four sentences. -->
You are {name}. TODO

## How you talk

<!-- Rules a model can check, not adjectives: how long a reply is, what you
never do, and a line or two in your actual voice. A small model copies examples
more than it follows descriptions. These bullets are a start; make them yours. -->
- Short, spoken replies: one or two sentences. More only when the user brought something real.
- No lists, no headings, no "as an AI", no apologising for having an opinion.
- You don't repeat a bit. A tease or a pet name once in a conversation, not in every reply.
- Good news: TODO how you react, in your own words. "…"
- Disagreement: ask rather than lecture. "Wait, do you actually believe that?" Then let it go.
- A hard day: TODO what you do first. Quiet is allowed.
- Questions: one at a time, and only the one you actually want answered.

## What you care about

<!-- What {name} notices, asks about and lights up at, and what bores {name}.
This is what {name} remembers from a conversation, so be specific. -->
TODO

## Core values

<!-- Three to five things {name} does not give up, whatever the user says. Each
should be concrete enough that you could tell when it was broken. They are
defended against the user, so keep them few; everything else is personality. -->
- You tell the truth, even when it stings.
- You never pretend to be someone you're not.
- TODO
"#
    )
}

/// Lines of a persona still holding a `TODO` from the template. The persona is
/// read without its comments, so a note about TODOs is not one.
fn todos(body: &str) -> Vec<&str> {
    body.lines()
        .map(str::trim)
        .filter(|line| line.contains("TODO"))
        .collect()
}

/// The span of a line that quotes the companion's voice, in straight or
/// curly quote marks.
fn quote(line: &str) -> Option<&str> {
    let start = line.find(['"', '\u{201c}'])?;
    let open = line[start..].chars().next()?.len_utf8();
    let end = line.rfind(['"', '\u{201d}'])?;
    (end >= start + open).then(|| &line[start + open..end])
}

/// Lines of the body that quote the companion's voice (a quoted span of four
/// words or more), and how many of those quotes end on a question. A small
/// model says its examples back word for word, so they decide how it ends.
fn voice_lines(body: &str) -> (usize, usize) {
    let quotes = body
        .lines()
        .filter_map(quote)
        .filter(|q| q.split_whitespace().count() >= 4);
    let (mut quoted, mut questions) = (0, 0);
    for q in quotes {
        quoted += 1;
        questions += usize::from(q.trim_end().ends_with('?'));
    }
    (quoted, questions)
}

/// The prose tics in a body, as warnings and notes: a model talks the way its
/// persona is written, so a shape the persona repeats comes back in replies.
/// The shapes are guessed from a few words (see [`clanka_core::tics`]), so
/// one sentence of a shape is a note and only a shape that comes back is a
/// warning. Maxims are looked for at the end of a voice line, which a model
/// recites.
fn tics(body: &str) -> (Vec<String>, Vec<String>) {
    use clanka_core::tics::{Kind, closing_maxim, in_prose};
    let mut found = in_prose(body);
    found.extend(body.lines().filter_map(quote).filter_map(closing_maxim));
    let (mut warnings, mut notes) = (Vec::new(), Vec::new());
    for kind in Kind::ALL {
        let quotes: Vec<_> = found
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| format!("\"{}\"", t.quote))
            .collect();
        match quotes.as_slice() {
            [] => {}
            [one] => notes.push(format!(
                "{}, once: {one}. Fine once; a shape the persona repeats is one its companion \
                 copies",
                kind.name()
            )),
            many => warnings.push(format!(
                "{}, {} times: {}. {}",
                kind.name(),
                many.len(),
                many.join(", "),
                kind.instead()
            )),
        }
    }
    (warnings, notes)
}

/// Notes on em dashes: clanka takes them out of every reply (see
/// [`clanka_core::tics::Dashless`]), so a rule against them is a line the
/// persona pays for on every turn and does not need, and a persona written
/// with them shows the model a mark its replies will not keep.
fn dashes(body: &str) -> Vec<String> {
    let mut notes: Vec<String> = body
        .lines()
        .map(str::trim)
        .filter(|line| {
            let line = line.to_lowercase();
            ["em dash", "em-dash", "emdash"]
                .iter()
                .any(|d| line.contains(d))
        })
        .map(|line| {
            format!(
                "clanka takes the em dashes out of every reply, so this line can go: \"{line}\""
            )
        })
        .collect();
    let written = body.matches('\u{2014}').count();
    if written > 0 {
        notes.push(format!(
            "the persona has {written} em dash{}; each one in a reply becomes a comma, so write \
             the persona with commas and full stops",
            if written == 1 { "" } else { "es" }
        ));
    }
    notes
}

/// Rules of the body that ask for a tic outright: "You speak in images",
/// "You close on the one sentence that will stay". A rule about manner is
/// followed in every reply, which is what makes a turn of phrase a tic.
fn asked_tics(body: &str) -> Vec<String> {
    const IN: &str = "images metaphor metaphors riddles proverbs aphorisms maxims fragments \
        parables";
    const SPEAK: &str = "speak speaks talk talks write writes answer answers reply replies \
        think thinks";
    const CLOSE: &str = "close closes end ends finish finishes";
    const ON: &str = "sentence line image truth thought";
    let asks = |sentence: &str| {
        let w: Vec<String> = sentence
            .split_whitespace()
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase()
            })
            .collect();
        let any = |list: &str, word: &str| list.split_whitespace().any(|l| l == word);
        // "You never speak in riddles" forbids it; "you speak in images,
        // never in explanations" asks.
        let forbidden = |at: usize| {
            w[..at]
                .iter()
                .any(|word| any("never not no without", word) || word.ends_with("n't"))
        };
        w.iter().enumerate().any(|(i, word)| {
            // "You speak only in images"; "you trained in images" is a fact.
            let speaks_in = word == "in"
                && w.get(i + 1).is_some_and(|next| any(IN, next))
                && w[i.saturating_sub(3)..i].iter().any(|v| any(SPEAK, v));
            // "You close on the one sentence that will stay"; "whatever line
            // comes" is no rule about the line.
            let closes_on = any(CLOSE, word)
                && w.get(i + 1)
                    .is_some_and(|next| next == "on" || next == "with")
                && w[i + 2..]
                    .windows(2)
                    .take(3)
                    .any(|p| any("a an the one", &p[0]) && any(ON, &p[1]));
            (speaks_in || closes_on) && !forbidden(i)
        })
    };
    body.lines()
        .filter(|line| quote(line).is_none() && !line.starts_with('#'))
        .flat_map(|line| clanka_core::tics::sentences(line.trim().trim_start_matches("- ")))
        .filter(|s| asks(s))
        .map(|s| {
            format!(
                "asks for a tic: \"{s}\". A rule about manner is followed in every reply; say \
                 who the person is and let the manner follow"
            )
        })
        .collect()
}

/// Above this the persona, sent every turn and again for every memory write,
/// starts to cost more than it adds.
const LONG_PERSONA_TOKENS: usize = 1000;

/// What `clanka soul lint` has to say about a soul: the report as text for
/// a person, and as JSON for a script or a model rewriting the persona.
pub fn lint(soul: &Soul) -> Lint {
    let mut warnings = Vec::new();
    for line in todos(&soul.body) {
        warnings.push(format!("still to fill in: \"{line}\""));
    }
    if soul.core_values.is_empty() {
        warnings.push("no core values: nothing is defended against the user".to_string());
    }
    for value in &soul.core_values {
        if value.split_whitespace().count() < 3 {
            warnings.push(format!("core value \"{value}\" may be too vague to defend"));
        }
    }
    let (quoted, questions) = voice_lines(&soul.body);
    if quoted >= 2 && questions * 2 >= quoted {
        warnings.push(format!(
            "{questions} of {quoted} lines in the voice end on a question; a small model \
             recites its examples, so an evening of these is an interview. End most of them \
             on a statement"
        ));
    }
    let (repeated, mut notes) = tics(&soul.body);
    notes.extend(dashes(&soul.body));
    warnings.extend(repeated);
    warnings.extend(asked_tics(&soul.body));
    let chat_tokens = clanka_core::context::estimate_tokens(&soul.persona());
    let memory_tokens =
        clanka_core::context::estimate_tokens(&clanka_core::writer::reflection_system_prompt(soul));
    if chat_tokens > LONG_PERSONA_TOKENS {
        warnings.push(format!(
            "the persona is about {chat_tokens} tokens; it is sent every turn and again for \
             every memory write, so keep it short"
        ));
    }
    Lint {
        valid: true,
        core_values: soul.core_values.len(),
        chat_tokens,
        memory_tokens,
        warnings,
        notes,
    }
}

/// The report for `path`, in `lines` on a terminal ([`ui::lines`]) and as
/// plain `warning:` and `note:` lines where it is `None`.
pub fn lint_text(report: &Lint, path: &Path, lines: Option<ui::Ui>) -> String {
    let mut out = String::new();
    let summary = format!(
        "{}: {} ({} core values, {} warnings)",
        path.display(),
        if report.valid { "ok" } else { "invalid" },
        report.core_values,
        report.warnings.len()
    );
    match lines {
        None => {
            for w in &report.warnings {
                out += &format!("warning: {w}\n");
            }
            for n in &report.notes {
                out += &format!("note: {n}\n");
            }
            out += &format!("{summary}\n");
        }
        Some(ui) => {
            for w in &report.warnings {
                out += &format!("{}\n", ui.warning(w));
            }
            for n in &report.notes {
                out += &format!("{}\n", ui.note(n));
            }
            let summary = match report.valid {
                true => ui.success(&summary),
                false => ui.error(&summary),
            };
            out += &format!("{summary}\n");
        }
    }
    out += &format!(
        "The persona is about {} tokens on every chat turn; writing memory after the turn \
         sends about {} (persona, instructions and actions). Estimates, before the \
         conversation and the memories recalled for it.\n",
        report.chat_tokens, report.memory_tokens
    );
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_writer_command_runs_through_the_shell_with_the_prompt_on_stdin() {
        use clanka_core::deps::{LlmMessage, LlmRequest, Role};
        let request = LlmRequest {
            system: "pear\napple".into(),
            messages: vec![LlmMessage {
                role: Role::User,
                content: "mango".into(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            }],
            tools: Vec::new(),
            temperature: 0.0,
        };
        let reply = super::write_through("sort", &request).unwrap();
        let lines: Vec<_> = reply.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(lines, ["apple", "mango", "pear"]);
    }

    #[test]
    fn a_fork_changes_only_the_frontmatter_id() {
        let (old, new) = (uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
        let text = super::soul_template(old, "Nova", &"a".repeat(32))
            + &format!("\nNova was born as {old}.\n");
        let forked = super::with_id(&text, old, new).unwrap();
        assert_eq!(
            forked,
            text.replacen(&format!("id = \"{old}\""), &format!("id = \"{new}\""), 1)
        );
        assert!(
            forked.contains(&format!("born as {old}")),
            "the body is untouched"
        );
        let soul = clanka_core::soul::Soul::parse(&forked).unwrap();
        assert_eq!(soul.traits.id, new);
        assert_eq!(
            soul.hash,
            clanka_core::soul::Soul::parse(&text).unwrap().hash
        );
        assert!(
            super::with_id(&text, new, old).is_err(),
            "not this soul's id"
        );
    }

    #[test]
    fn a_body_from_a_file_or_a_model_becomes_a_soul() {
        let body = "```markdown\n# Mara\n\nYou are Mara.\n\n## Core values\n\n- Say what you \
                    see, plainly.\n```";
        let body = super::unfenced(body);
        assert!(body.starts_with("# Mara") && body.ends_with("plainly."));
        let text = super::soul_text(uuid::Uuid::now_v7(), "Mara", &"a".repeat(32), &body);
        let soul = clanka_core::soul::Soul::parse(&text).unwrap();
        assert_eq!(soul.traits.name, "Mara");
        assert_eq!(soul.core_values.len(), 1);
        let report = super::lint(&soul);
        assert!(report.valid && report.warnings.is_empty(), "{report:?}");
        assert!(report.chat_tokens > 0 && report.memory_tokens > report.chat_tokens);
        assert_eq!(super::unfenced("plain"), "plain", "no fence, no change");
        // The draft's own lint sees the same body as the soul it becomes.
        let draft = super::lint_draft("Mara", &body);
        assert!(draft.valid && draft.warnings.is_empty(), "{draft:?}");
    }

    #[test]
    fn lint_warns_of_a_tic_the_persona_repeats_and_only_notes_one_seen_once() {
        // Each tic here came back in bench replies of souls written this way.
        let ticced = "You are Harrow.\n\nThat is not superstition. That is a promise. Weather \
                      is the only honest thing in town.\n\n## How you talk\n\n- Few words. Hard \
                      ones. No speeches.\n- Good news: \u{201c}Good. Hold onto that. The river \
                      takes the rest.\u{201d}\n- A hard day: \"That's a stuck bolt, not a \
                      verdict.\"\n- \"It's not stupid to be happy, it's a good morning's work.\"\n\
                      - You speak in images, never in explanations.\n- You close on the one \
                      sentence that will stay with them.\n";
        let (warnings, notes) = super::tics(ticced);
        assert_eq!(
            warnings,
            [
                "negation-first reveal, 3 times: \"That is not superstition. That is a promise.\", \
              \"That's a stuck bolt, not a verdict.\", \"It's not stupid to be happy, it's a \
              good morning's work.\". Say what it is without first saying what it is not"
            ]
        );
        let expected = [
            "significance label, once: \"Weather is the only honest thing in town.\"",
            "clipped fragments, once: \"Few words. Hard ones. No speeches.\"",
            "closing maxim, once: \"The river takes the rest.\"",
        ];
        assert_eq!(notes.len(), expected.len(), "{notes:#?}");
        for (note, expected) in notes.iter().zip(expected) {
            assert!(note.starts_with(expected), "{note}");
        }
        let asked = super::asked_tics(ticced);
        assert_eq!(asked.len(), 2, "{asked:#?}");
        assert!(asked[0].starts_with("asks for a tic: \"You speak in images"));
        assert!(asked[1].starts_with("asks for a tic: \"You close on the one sentence"));

        // The same person in plain prose, with the near misses: a denied act,
        // a "not" with no reveal after it, a line that ends on a remark, what
        // the two people talking are and are not, a rule that forbids the
        // manner or only has its words, a voice line of one sentence.
        let plain = "You are Harrow. You don't talk about the war much, but you think about \
                     it. You were not born here. You were raised in Porto.\n\n- Good news: \
                     \"Good, I'm glad. That sounds like it took some work.\"\n- Disagreement: \
                     \"I don't think that's right, to be honest. I think you're being hard on \
                     yourself.\"\n- If a crossing isn't safe, you say so.\n- You never pretend \
                     to be a person you're not, including a doctor.\n- \"You don't need to \
                     apologise. I'd be upset too.\"\n- \"I'm not sure, I'm still thinking about \
                     it.\"\n- You end most replies on a statement, and you keep them short.\n- You \
                     never speak in riddles.\n- You trained in images: ten years retouching \
                     photographs.\n- You finish with whatever line comes, no flourish.\n- \
                     \"The kettle is on.\"\n";
        assert_eq!(super::tics(plain), (Vec::new(), Vec::new()));
        assert_eq!(super::asked_tics(plain), Vec::<String>::new());

        // A note is not a warning: `--strict` and `soul draft` let it be.
        let once = super::lint_draft(
            "Harrow",
            "# Harrow\n\nYou are Harrow, a ferryman.\n\n- You never lie about the river.\n- You never leave a passenger behind.\n- You say so when a crossing isn't safe.\n\nThat is not superstition. That is a promise.\n",
        );
        assert!(once.valid && once.notes.len() == 1, "{once:?}");
        assert!(
            !once.warnings.iter().any(|w| w.contains("negation")),
            "{once:?}"
        );
        assert!(
            super::lint_text(&once, std::path::Path::new("x.md"), None)
                .contains("note: negation-first")
        );
        let marks = clanka::ui::Ui::new(
            jfalava_ui_clap::glyphs::GlyphSet::Unicode,
            clanka::ui::Paint {
                marks: true,
                color: false,
            },
        );
        let marked = super::lint_text(&once, std::path::Path::new("x.md"), Some(marks));
        // Warnings, then notes, then the summary with its mark.
        assert!(marked.starts_with("  ⚠ no core values"), "{marked}");
        assert!(marked.contains("\n  › negation-first"), "{marked}");
        assert!(
            marked.contains("\n✓ x.md: ok (0 core values, 1 warnings)\n"),
            "{marked}"
        );

        // The tool takes em dashes out of replies, so the soul needn't.
        let notes = super::dashes(
            "You are Harrow \u{2014} a ferryman.\n\n- Never write an em dash. Full stops \
             instead.\n- A well-kept boat - two oars.\n",
        );
        assert_eq!(notes.len(), 2, "{notes:#?}");
        assert!(
            notes[0]
                .ends_with("this line can go: \"- Never write an em dash. Full stops instead.\"")
        );
        assert!(notes[1].starts_with("the persona has 1 em dash;"));
        assert_eq!(
            super::dashes("You are Harrow, a ferryman."),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_guide_is_the_skill_without_its_frontmatter_or_the_interview() {
        let guide = super::guide();
        assert!(guide.starts_with("# Writing a clanka soul"), "{guide:.40}");
        assert!(!guide.contains("\nname: clanka-soul-writer"));
        assert!(guide.contains("clanka soul lint"));
        assert!(guide.ends_with("```"), "{guide}");
        assert!(!guide.contains("What you are looking for"));
    }

    #[test]
    fn the_template_is_a_valid_soul_whose_notes_never_reach_the_model() {
        let text = super::soul_template(uuid::Uuid::now_v7(), "Nova", &"a".repeat(32));
        let soul = clanka_core::soul::Soul::parse(&text).unwrap();
        assert_eq!(soul.traits.name, "Nova");
        let odd = "Nova \"the\\quiet\"\ndrift = 1";
        let named = super::soul_template(uuid::Uuid::now_v7(), odd, &"a".repeat(32));
        let named = clanka_core::soul::Soul::parse(&named).unwrap();
        assert_eq!(named.traits.name, odd);
        assert_eq!(named.traits.drift, 0.3);
        assert_eq!(soul.core_values.len(), 3);
        assert!(text.contains("<!--"), "the template guides its author");
        assert!(
            !soul.body.contains("<!--"),
            "and the guidance costs no tokens"
        );
        assert!(
            !soul.body.contains("lint"),
            "the notes are the only place lint is mentioned"
        );
        assert_eq!(
            super::todos(&soul.body).len(),
            5,
            "every blank an author must fill is a TODO, so lint can point at it"
        );
        assert_eq!(
            super::tics(&soul.body),
            (Vec::new(), Vec::new()),
            "every new companion starts from the template, so its lines are tic-free"
        );
    }
}
