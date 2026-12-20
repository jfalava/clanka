//! `clanka chat`: talk with a companion in the terminal. One model does both
//! jobs: it writes each reply, then reflects on the exchange in the background
//! as the writer. Lines in, replies out as they are written; `/sleep` ends the
//! conversation, and so does a `zz` goodnight, after the companion's reply;
//! `/triage` prints [`crate::triage`]'s report. Turns go through
//! [`crate::turn`], like every other front end.
//!
//! A message starting with `~~` is a dream; sent mid-conversation, it ends the
//! conversation first, which is slept on behind the dream. A dream's replies
//! may call `wake_up`, so they arrive whole instead of as they are written;
//! when the companion wakes, the chat goes on awake while what stays of the
//! dream is decided. Leaving mid-dream drops it. A companion granted lore may
//! call `read_lore` in any reply, which then arrives whole too.

use crate::status::{Outcome, Session, State};
use crate::turn::{self, Opened};
use crate::ui::{self, Paint};
use anyhow::{Result, bail};
use clanka_core::deps::{Llm, LlmMessage, LlmRequest, LlmResponse, Role};
use clanka_core::model::Speaker;
use clanka_core::tics::Dashless;
use clanka_core::{Companion, Consolidated, WakeReport, dream, lore};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// Replies are in character, not bookkeeping, so warmer than the writer's 0.2.
const TEMPERATURE: f32 = 0.8;

/// Rounds of tool calls one reply may make before it must answer.
const TOOL_ROUNDS: usize = 3;

/// Said after a reply failed. Not "say it again": that would record it twice.
const KEPT: &str = "Your message was kept; go on and the next reply answers it too.";

/// `log` is the diagnostics log `/triage` reads, or `None` when it is off.
pub fn run(chat: Companion, writer: Companion, log: Option<PathBuf>) -> Result<()> {
    converse(
        chat,
        writer,
        log,
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        // A note may come from a reflection while the reply's row is up.
        crate::ui::Above(std::io::stderr()),
        crate::status::session(),
    )
}

/// [`run`] on any streams: lines come from `input`, replies go to `out`, the
/// prompt and clanka's own notes go to `notes`, and `status` hears what the
/// chat is doing: at rest, replying, a reply ready, and how it ended.
// Each stream is its own argument so tests can hand in their own.
#[allow(clippy::too_many_arguments)]
pub fn converse(
    mut chat: Companion,
    writer: Companion,
    log: Option<PathBuf>,
    input: impl BufRead,
    mut out: impl Write,
    notes: impl Write + Send + 'static,
    status: Session,
) -> Result<()> {
    if chat.is_frozen()? {
        bail!("memory is frozen by the doctor; unfreeze it before chatting");
    }
    // Plain unless the binary set a look for its own streams: a caller with
    // other streams gets what it always got.
    let look = ui::look();
    let notes = Notes(Arc::new(Mutex::new(Box::new(notes))), look.err);
    let writer = Arc::new(Mutex::new(writer));
    let mut reflections: Vec<JoinHandle<()>> = Vec::new();
    let name = chat.soul().traits.name.clone();
    let you = format!("{} ", look.err.paint(ui::BOLD, "you>"));
    let speaker = format!("{} ", look.out.paint(ui::CYAN.bold(), &format!("{name}>")));
    let reflecting = Reflecting {
        status: status.clone(),
        running: Arc::default(),
    };
    status.report(State::Idle, &format!("Chatting with {name}"), None);
    // Leaving is not a result to come back to; falling asleep is.
    let mut outcome = Outcome::Idle;
    let mut lines = input.lines();
    loop {
        // The terminal or pipe is gone: the conversation is over.
        if !notes.tell(&you, false) {
            break;
        }
        let Some(line) = lines.next() else { break };
        let message = line?;
        let message = message.trim();
        if message.is_empty() {
            continue;
        }
        // What clanka did lately, from its own log: never a turn, never recorded.
        if message == "/triage" {
            notes.say(&crate::triage::report(&chat, log.as_deref())?);
            continue;
        }
        if let Some(args) = message.strip_prefix("/lore")
            && (args.is_empty() || args.starts_with(' '))
        {
            match turn::lore_command(&mut chat, args) {
                Ok(text) => notes.say(&text),
                Err(e) => notes.say(&format!("lore: {e}")),
            }
            continue;
        }
        if message == "/sleep" {
            finish(&mut reflections);
            chat.drop_lost_dream()?;
            // In a dream, sleep is waking up.
            if let Some(night) = chat.dreaming()?.or(chat.session_in_progress()?) {
                chat.close_night(night)?;
            }
            outcome = settle_now(&writer, &notes, &name, &status);
            break;
        }

        let mut open = match turn::open(&mut chat, message, true, None)? {
            Opened::Doctor => {
                notes.say("Memory frozen for the doctor. Nothing was recorded.");
                break;
            }
            Opened::Frozen => bail!("memory is frozen by the doctor; unfreeze it before chatting"),
            // A chat in the terminal is never out of character itself.
            Opened::Ooc { .. } | Opened::OocElsewhere | Opened::Spent => bail!(
                "memory is frozen while a Hermes chat is out of character; `/ooc resume` there, \
                 or `clanka doctor unfreeze`"
            ),
            Opened::Open(open) => *open,
        };
        status.phase(&format!("{name} is replying"));
        let mut system = open.context.render();
        for hint in open.hints() {
            system = format!("{system}\n\n{hint}");
        }
        let said = open
            .context
            .turns
            .iter()
            .map(|t| {
                let role = match t.speaker {
                    Speaker::User => Role::User,
                    Speaker::Companion => Role::Assistant,
                };
                (role, t.content.as_str())
            })
            .chain([(Role::User, open.message.as_str())]);
        let mut messages: Vec<LlmMessage> = Vec::new();
        for (role, content) in said {
            match messages.last_mut() {
                // A message whose reply failed is on record with no reply after
                // it. It goes out joined to the next: many providers refuse
                // two user messages in a row.
                Some(last) if last.role == Role::User && role == Role::User => {
                    last.content.push_str("\n\n");
                    last.content.push_str(content);
                }
                _ => messages.push(LlmMessage {
                    role,
                    content: content.to_owned(),
                    tool_calls: Vec::new(),
                    tool_call_id: None,
                }),
            }
        }
        let mut tools = Vec::new();
        if open.pending.dream {
            tools.push(dream::wake_up_tool());
        }
        // Only a companion with lore to read is offered read_lore: a reply
        // that may call a tool arrives whole instead of as it is written.
        if !chat.readable_lore()?.is_empty() {
            tools.push(lore::read_lore_tool());
        }
        let mut request = LlmRequest {
            system,
            messages,
            tools,
            temperature: TEMPERATURE,
        };
        let mut reply = speak(
            chat.deps().llm.as_ref(),
            &request,
            &speaker,
            &mut out,
            &status,
        );
        // Tool calls are answered before the reply goes on. wake_up is
        // answered once: what the model wrote before the call is still the
        // dream, and what it writes after the answer is the moment it wakes,
        // or more of the dream. read_lore opens the entry for the rest of the
        // conversation. The text on every side of the calls is the reply.
        let mut before = Vec::new();
        let mut rounds = 0;
        while rounds < TOOL_ROUNDS
            && let Ok(called) = &reply
            && !called.tool_calls.is_empty()
        {
            let called = called.clone();
            rounds += 1;
            let woke = match turn::wake_call(&called.tool_calls) {
                Some(because) => Some(turn::wake_up(&chat, &mut open.pending, &because)?.1),
                None => None,
            };
            before.push(called.text.trim().to_owned());
            request.messages.push(LlmMessage {
                role: Role::Assistant,
                content: called.text,
                tool_calls: called.tool_calls.clone(),
                tool_call_id: None,
            });
            for call in &called.tool_calls {
                let answer = match (call.name.as_str(), woke) {
                    (dream::WAKE_UP, Some(answer)) => answer.to_owned(),
                    ("read_lore", _) => {
                        let args: serde_json::Value =
                            serde_json::from_str(&call.arguments).unwrap_or_default();
                        chat.read_lore(args["entry"].as_str().unwrap_or_default())
                            .unwrap_or_else(|e| format!("error: {e}"))
                    }
                    (other, _) => format!("error: there is no tool {other}"),
                };
                request.messages.push(LlmMessage {
                    role: Role::Tool,
                    content: answer,
                    tool_calls: Vec::new(),
                    tool_call_id: Some(call.id.clone()),
                });
            }
            // The last round's answer is followed by the reply, with no tools.
            request
                .tools
                .retain(|t| rounds < TOOL_ROUNDS && !(woke.is_some() && t.name == dream::WAKE_UP));
            // The first reply's text took the row away; this one waits again.
            status.phase(&format!("{name} is replying"));
            reply = speak(
                chat.deps().llm.as_ref(),
                &request,
                &speaker,
                &mut out,
                &status,
            );
        }
        let reply = reply.map(|r| {
            before
                .iter()
                .map(String::as_str)
                .chain([r.text.trim()])
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n")
        });
        let reply = match reply {
            Ok(reply) if !reply.is_empty() => reply,
            // The message is already recorded: the next reply answers both,
            // and the reflection on that exchange reads both.
            Ok(_) => {
                notes.say(&format!("clanka: the model sent an empty reply. {KEPT}"));
                let why = "the model sent an empty reply";
                status.report(State::Error, &format!("No reply from {name}"), Some(why));
                continue;
            }
            Err(e) => {
                notes.say(&format!("clanka: no reply: {e}\nclanka: {KEPT}"));
                let why = e.to_string();
                status.report(State::Error, &format!("No reply from {name}"), Some(&why));
                continue;
            }
        };
        let (dreaming, sleep, consolidates) = (
            open.pending.dream,
            open.pending.sleep,
            open.pending.consolidates(),
        );
        let (user_turn, companion_turn) = turn::end(&mut chat, open.pending, &reply)?;
        status.report(State::Done, &format!("{name} replied"), None);
        // A `zz` goodnight: sleep reads the whole conversation, this exchange
        // included, so it is not reflected on. The chat ends with the night.
        if sleep {
            finish(&mut reflections);
            outcome = settle_now(&writer, &notes, &name, &status);
            break;
        }
        // The companion woke, or `~~` ended the conversation before the
        // dream: what stays is decided behind the chat, which goes on.
        if consolidates {
            let (writer, notes, reflecting, name) = (
                writer.clone(),
                notes.clone(),
                reflecting.clone(),
                name.clone(),
            );
            reflecting.begin(&format!("{name} is settling the night"));
            reflections.push(std::thread::spawn(move || {
                let failed = settle(&writer, &notes, &name).err();
                reflecting.end(failed);
            }));
        }
        // Nothing of a dream is kept as it happens: it is decided on waking.
        if dreaming {
            continue;
        }
        // Same model, separate call, off the hot path.
        let (writer, notes, reflecting) = (writer.clone(), notes.clone(), reflecting.clone());
        let turns = format!("turns {user_turn}–{companion_turn}");
        reflecting.begin(&format!("{name} is reflecting on {turns}"));
        reflections.push(std::thread::spawn(move || {
            let reflected = lock(&writer).reflect(user_turn, companion_turn);
            let failed = reflected
                .err()
                .map(|e| format!("reflection on {turns} failed: {e}"));
            if let Some(failed) = &failed {
                notes.say(&format!("clanka: {failed}"));
            }
            reflecting.end(failed);
        }));
        reflections.retain(|r| !r.is_finished());
    }
    finish(&mut reflections);
    // A dream that didn't end by waking is dropped: nothing of it is kept.
    if chat.drop_dream()?.is_some() {
        notes.say(&format!(
            "clanka: the dream ended before {name} woke; nothing of it was kept."
        ));
    }
    status.close(outcome);
    Ok(())
}

/// Sends `request` and prints the reply after `speaker`, as the model writes it
/// when it can stream (a reply that may call a tool arrives whole), without
/// its em dashes: what is shown is what [`turn::end`] records. The live row
/// that says a reply is on its way goes when the reply's first words come.
fn speak(
    llm: &dyn Llm,
    request: &LlmRequest,
    speaker: &str,
    out: &mut impl Write,
    status: &Session,
) -> clanka_core::Result<LlmResponse> {
    let mut started = false;
    let mut dashless = Dashless::default();
    let reply = llm.stream(request, &mut |piece| {
        let piece = dashless.push(piece);
        let piece = if started {
            piece.as_str()
        } else {
            piece.trim_start()
        };
        if piece.is_empty() {
            return;
        }
        if !started {
            status.quiet();
            let _ = write!(out, "{speaker}");
            started = true;
        }
        let _ = write!(out, "{piece}");
        let _ = out.flush();
    });
    if started {
        let _ = writeln!(out, "{}", dashless.finish().trim_end());
    }
    reply
}

/// Consolidates what ended while the chat ends with it, and says so.
fn settle_now(writer: &Mutex<Companion>, notes: &Notes, name: &str, status: &Session) -> Outcome {
    status.phase(&format!("{name} is falling asleep"));
    match settle(writer, notes, name) {
        Ok(said) => {
            status.summary(&said);
            Outcome::Done
        }
        Err(why) => Outcome::Error(why),
    }
}

/// Sleeps on every night and wakes from every dream that ended
/// ([`Companion::consolidate`]), and says what each left.
fn settle(
    writer: &Mutex<Companion>,
    notes: &Notes,
    name: &str,
) -> std::result::Result<String, String> {
    match lock(writer).consolidate() {
        Ok(done) => {
            let said: Vec<String> = done
                .iter()
                .map(|c| match c {
                    Consolidated::Slept(report) => format!(
                        "{name} is asleep: {} memories shifted, {} unresolved things weigh more.",
                        report.drifted.len(),
                        report.escalated.len()
                    ),
                    Consolidated::Woke(report) => woke(name, report),
                })
                .collect();
            for line in &said {
                notes.say(line);
            }
            Ok(said.join(" "))
        }
        Err(e) => {
            let why =
                format!("{name} couldn't settle the night: {e}. It is tried again next time.");
            notes.say(&format!("clanka: {why}"));
            Err(why)
        }
    }
}

/// What waking left, in a line.
fn woke(name: &str, report: &WakeReport) -> String {
    let seared = if report.seared.is_some() {
        "; one thing an echo showed stays, burned in"
    } else {
        ""
    };
    format!(
        "{name} wakes: {} fragments linger, {} memories shifted{seared}.",
        report.fragments.len(),
        report.drifted.len()
    )
}

/// Where the prompt and clanka's notes go: stderr in a terminal. Shared with
/// the reflections, which report their failures from their own threads.
#[derive(Clone)]
struct Notes(Arc<Mutex<Box<dyn Write + Send>>>, Paint);

impl Notes {
    /// Writes the text, and says whether anyone is still there to read it.
    /// `eprintln!` panics on a closed terminal or pipe, and a panic here would
    /// end the process under a reflection that is still writing.
    fn tell(&self, text: &str, line: bool) -> bool {
        let mut notes = lock(&self.0);
        let end = if line { "\n" } else { "" };
        // One write: each write takes the live row away and puts it back, so
        // a line written in pieces gets the row drawn into it.
        notes
            .write_all(format!("{text}{end}").as_bytes())
            .and_then(|()| notes.flush())
            .is_ok()
    }

    /// A line of its own. clanka's asides are dimmed where there is color:
    /// they are not the companion's and not a result.
    fn say(&self, text: &str) {
        if text.starts_with("clanka:") {
            self.tell(&self.1.paint(ui::DIM, text), true);
        } else {
            self.tell(text, true);
        }
    }
}

/// The reflections' own status record: they run while the chat itself is at
/// rest or replying, so the root record can't speak for them.
#[derive(Clone)]
struct Reflecting {
    status: Session,
    /// How many are running or waiting their turn, and why the last one to
    /// fail did.
    running: Arc<Mutex<(usize, Option<String>)>>,
}

impl Reflecting {
    const ID: &'static str = "reflect";
    const TITLE: &'static str = "Reflection";

    fn begin(&self, what: &str) {
        let mut running = lock(&self.running);
        if running.0 == 0 {
            running.1 = None;
        }
        running.0 += 1;
        self.status
            .child(Self::ID, State::Working, Self::TITLE, what);
    }

    /// The record goes when the last one ends, unless one failed: that stays
    /// until the next begins.
    fn end(&self, failed: Option<String>) {
        let mut running = lock(&self.running);
        running.0 -= 1;
        if failed.is_some() {
            running.1 = failed;
        }
        if running.0 > 0 {
            return;
        }
        match &running.1 {
            Some(why) => self.status.child(Self::ID, State::Error, Self::TITLE, why),
            None => self.status.clear(Self::ID),
        }
    }
}

/// Waits for reflections still running, so none is cut off at exit or sleep.
fn finish(reflections: &mut Vec<JoinHandle<()>>) {
    for r in reflections.drain(..) {
        let _ = r.join();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
