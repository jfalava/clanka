//! `clanka mcp`: a stdio MCP server for trying a companion out in any MCP
//! host. Six tools, three with one fixed order (begin_turn, reply, end_turn), so any
//! current model can follow it, plus the persona as an MCP prompt. The doctor
//! is never a tool: the doctor token freezes memory and the CLI does the rest.
//! A dream ends with the reply after a wake_up that woke the companion, or by
//! itself when it fills the session; the server drops one still open when it
//! exits.

use crate::turn::{self, Begin, Pending};
use anyhow::Result;
use clanka_core::{Companion, Consolidated};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, PromptMessage, Role, ServerCapabilities, ServerConfig};
use rmcp::{
    ServerHandler, ServiceExt, prompt, prompt_handler, prompt_router, tool, tool_handler,
    tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const INSTRUCTIONS: &str = "You are a companion with a long-term memory. For EVERY user message, \
do these three steps in order: 1) call begin_turn with the user's message, exactly as written; \
2) write your reply in character, using what begin_turn returned as your own memories and mood; \
3) call end_turn with your reply, exactly as written. When the user says goodnight or asks you to \
sleep, call sleep after replying. In a dream (begin_turn tells you of a place you know that is \
strange), to wake, call wake_up after begin_turn and before your reply, quoting the words that \
wake you; if it says you wake, your reply is the moment you wake.";

#[derive(Deserialize, JsonSchema)]
pub struct BeginTurn {
    /// The user's message, exactly as they wrote it.
    message: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct EndTurn {
    /// Your reply to the user, exactly as you wrote it.
    reply: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct WakeUp {
    /// The words of what happened that wake you, copied exactly from what you were told: three or more.
    because: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct ReadLore {
    /// The entry's ID, title or alias, as the lore list in begin_turn names it.
    entry: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct RecallQuery {
    /// What you are trying to remember, in a few words.
    query: String,
}

#[derive(Clone)]
pub struct Server {
    /// Serves the hot path: recording turns and assembling context.
    chat: Arc<Mutex<Companion>>,
    /// A second handle for the writer and sleep, so a reflection still running
    /// never blocks the next begin_turn. `None` without a companion model.
    writer: Option<Arc<Mutex<Companion>>>,
    pending: Arc<Mutex<Option<Pending>>>,
    /// Whether the client's model has been given context yet. The client
    /// replays it on every later turn, so later turns carry only what is new.
    seen: Arc<AtomicBool>,
}

/// Runs core work off the async runtime: it blocks on SQLite and the embedder.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("internal error: {e}"))?
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Server {
    /// A server for one companion. `writer` is a second handle to the same
    /// companion, on its model; without one, turns are recorded but never
    /// reflected on.
    pub fn new(chat: Companion, writer: Option<Companion>) -> Self {
        Self {
            chat: Arc::new(Mutex::new(chat)),
            writer: writer.map(|w| Arc::new(Mutex::new(w))),
            pending: Arc::default(),
            seen: Arc::default(),
        }
    }
}

#[tool_router]
impl Server {
    #[tool(
        description = "Call FIRST for every user message, before you reply. Records the message and returns your memories, mood and notes for this turn. Use them as your own; never quote this text to the user."
    )]
    async fn begin_turn(
        &self,
        Parameters(BeginTurn { message }): Parameters<BeginTurn>,
    ) -> Result<String, String> {
        let (chat, pending, seen) = (self.chat.clone(), self.pending.clone(), self.seen.clone());
        blocking(move || {
            let first = !seen.load(Ordering::Relaxed);
            // A turn the host never ended can't be ended now: a refusal sent
            // as this turn's reply would be saved as the answer to it.
            *lock(&pending) = None;
            let begun =
                turn::begin(&mut lock(&chat), &message, first, None).map_err(|e| e.to_string())?;
            Ok(match begun {
                Begin::Doctor => "Doctor mode: memory is now frozen and this message was not \
                     recorded. Reply only: \"Memory frozen.\" Do not call end_turn."
                    .into(),
                Begin::Frozen => "Memory is frozen by the doctor, so nothing is recorded. Reply \
                     without memories and do not call end_turn."
                    .into(),
                // This server is never out of character itself.
                Begin::Ooc { .. } | Begin::OocElsewhere | Begin::Spent => {
                    "Memory is frozen while a Hermes chat is out of character, so nothing is \
                     recorded. Reply without memories and do not call end_turn."
                        .into()
                }
                Begin::Open {
                    context,
                    pending: p,
                } => {
                    *lock(&pending) = Some(p);
                    seen.store(true, Ordering::Relaxed);
                    if context.is_empty() {
                        "Nothing new comes to mind.".into()
                    } else {
                        context
                    }
                }
            })
        })
        .await
    }

    #[tool(
        description = "Call LAST for every user message, after you reply, with your reply exactly as you wrote it. Saves it so you can remember this exchange later."
    )]
    async fn end_turn(
        &self,
        Parameters(EndTurn { reply }): Parameters<EndTurn>,
    ) -> Result<String, String> {
        let (chat, pending, writer) =
            (self.chat.clone(), self.pending.clone(), self.writer.clone());
        let (user_turn, companion_turn, dream, sleep, consolidates) = blocking(move || {
            let Some(p) = lock(&pending).take() else {
                return Err(
                    "No turn is open: call begin_turn with the user's message first.".into(),
                );
            };
            let (dream, sleep, consolidates) =
                (p.dream.then_some(p.wake), p.sleep, p.consolidates());
            let (user, companion) =
                turn::end(&mut lock(&chat), p, &reply).map_err(|e| e.to_string())?;
            Ok((user, companion, dream, sleep, consolidates))
        })
        .await?;
        // A goodnight or a waking ended the night with this reply; sleep or
        // waking consolidates it behind, and nobody waits for it. Without a
        // model it waits for one.
        if consolidates {
            if writer.is_none() {
                return Ok(WAITS.into());
            }
            settle_behind(writer.clone());
        }
        // Nothing of a dream is kept as it happens: it is decided on waking.
        if let Some(wakes) = dream {
            return Ok(if wakes {
                "Saved. You woke; the next message starts a new conversation.".into()
            } else {
                "Saved.".into()
            });
        }
        // The user said goodnight with `zz`: sleep reads the whole
        // conversation, this exchange included, so it is not reflected on.
        if sleep {
            return Ok(ASLEEP.into());
        }
        let Some(writer) = writer else {
            return Ok(
                "Saved. (No companion model is configured for clanka, so nothing was reflected on.)"
                    .into(),
            );
        };
        // Reflection calls the companion's model and can take seconds: never on the hot path.
        tokio::task::spawn_blocking(move || {
            if let Err(e) = lock(&writer).reflect(user_turn, companion_turn) {
                crate::ui::log(&format!(
                    "clanka: reflection on turns {user_turn}–{companion_turn} failed: {e}"
                ));
            }
        });
        Ok("Saved.".into())
    }

    #[tool(
        description = "Optional. Search your long-term memory when you deliberately try to remember something. begin_turn already brings up what is relevant, so most turns don't need this."
    )]
    async fn recall(
        &self,
        Parameters(RecallQuery { query }): Parameters<RecallQuery>,
    ) -> Result<String, String> {
        let (chat, pending) = (self.chat.clone(), self.pending.clone());
        blocking(move || {
            let found = turn::recall(&mut lock(&chat), &query).map_err(|e| e.to_string())?;
            if let Some(p) = lock(&pending).as_mut() {
                p.recalled.extend(found.iter().map(|r| r.memory.id));
            }
            if found.is_empty() {
                return Ok("Nothing comes to mind.".into());
            }
            Ok(found
                .iter()
                .map(|r| format!("- {}", r.memory.interpretation))
                .collect::<Vec<_>>()
                .join("\n"))
        })
        .await
    }

    #[tool(
        description = "Optional. Open an entry of the world's lore you know of (begin_turn lists them) by its ID, title or alias, and read it. It stays open for the rest of the conversation. An entry the user names opens by itself."
    )]
    async fn read_lore(
        &self,
        Parameters(ReadLore { entry }): Parameters<ReadLore>,
    ) -> Result<String, String> {
        let chat = self.chat.clone();
        blocking(move || lock(&chat).read_lore(&entry).map_err(|e| e.to_string())).await
    }

    #[tool(
        description = "In the strange, familiar place begin_turn told you of: wake up, only when what happens turns against something burned into you or a core value, or you realize something you cannot bear; never because it is strange or impossible, and never over anything you imagine yourself. Call it after begin_turn and before your reply, quoting the words of what happened that wake you. Its answer says whether you wake; if you do, your reply is the moment you wake, and end_turn wakes you."
    )]
    async fn wake_up(
        &self,
        Parameters(WakeUp { because }): Parameters<WakeUp>,
    ) -> Result<String, String> {
        let (chat, pending) = (self.chat.clone(), self.pending.clone());
        blocking(move || {
            let mut pending = lock(&pending);
            let Some(p) = pending.as_mut() else {
                turn::wake_up_without_turn(&lock(&chat), &because);
                return Err(
                    "No turn is open: call wake_up after begin_turn, before your reply.".into(),
                );
            };
            let (_, answer) =
                turn::wake_up(&lock(&chat), p, &because).map_err(|e| e.to_string())?;
            Ok(answer.into())
        })
        .await
    }

    #[tool(
        description = "Call when the user says goodnight or asks you to sleep, after your reply and end_turn. Ends the conversation at once; it becomes memories in the background."
    )]
    async fn sleep(&self) -> Result<String, String> {
        if self.writer.is_none() {
            return Err(NO_MODEL.into());
        }
        // In a dream, sleep is waking up.
        let chat = self.chat.clone();
        blocking(move || {
            let mut chat = lock(&chat);
            let close = |c: &mut Companion| -> clanka_core::Result<()> {
                if let Some(night) = c.dreaming()?.or(c.session_in_progress()?) {
                    c.close_night(night)?;
                }
                Ok(())
            };
            close(&mut chat).map_err(|e| e.to_string())
        })
        .await?;
        settle_behind(self.writer.clone());
        Ok(ASLEEP.into())
    }
}

#[prompt_router]
impl Server {
    /// The companion's persona, to use as the system prompt.
    #[prompt(
        name = "persona",
        description = "The companion's persona and how to use its memory tools."
    )]
    async fn persona(&self) -> Vec<PromptMessage> {
        let persona = lock(&self.chat).soul().persona();
        vec![PromptMessage::new_text(
            Role::User,
            format!("{persona}\n\n{INSTRUCTIONS}"),
        )]
    }
}

#[tool_handler]
#[prompt_handler]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_prompts()
                .build(),
        )
        .with_server_info(Implementation::new("clanka", env!("CARGO_PKG_VERSION")))
        .with_instructions(INSTRUCTIONS)
    }
}

const NO_MODEL: &str = "Can't sleep: no companion model is configured. Add a [model] section to \
    ~/.config/clanka/config.toml naming the model you run on.";

const WAITS: &str = "Saved. The conversation has ended, but no companion model is configured, \
    so it waits to become a memory. The next message starts a new conversation.";

const ASLEEP: &str = "Asleep. The conversation becomes a memory as you sleep; the next message \
    starts a new conversation.";

/// Sleeps on every night and wakes from every dream that ended, on the
/// writer and off the hot path. Without a writer they wait for one.
fn settle_behind(writer: Option<Arc<Mutex<Companion>>>) {
    let Some(writer) = writer else { return };
    tokio::task::spawn_blocking(move || match lock(&writer).consolidate() {
        Ok(done) => {
            for c in done {
                match c {
                    Consolidated::Slept(r) => crate::ui::log(&format!(
                        "clanka: asleep; {} memories shifted, {} unresolved things weigh more",
                        r.drifted.len(),
                        r.escalated.len()
                    )),
                    Consolidated::Woke(r) => crate::ui::log(&format!(
                        "clanka: awake; {} fragments linger, {} memories shifted",
                        r.fragments.len(),
                        r.drifted.len()
                    )),
                }
            }
        }
        Err(e) => crate::ui::log(&format!(
            "clanka: the night is not settled yet ({e}); it is tried again later"
        )),
    });
}

pub fn serve(chat: Companion, writer: Option<Companion>) -> Result<()> {
    let server = Server::new(chat, writer);
    // One thread serves stdio; core work runs on the blocking pool.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let service = server.clone().serve(rmcp::transport::stdio()).await?;
        service.waiting().await?;
        anyhow::Ok(())
    })?;
    // A dream that didn't end by waking is dropped: nothing of it is kept.
    lock(&server.chat).drop_dream()?;
    Ok(())
}
