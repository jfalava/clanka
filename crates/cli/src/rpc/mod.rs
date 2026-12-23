//! `clanka rpc`: the clanka app's way in. JSON-RPC 2.0, one message per line,
//! on stdin and stdout; the app starts it as a child on this machine and over
//! `ssh <machine> clanka rpc` on another, so whoever may run it may already
//! run `clanka` itself. Nothing listens on a port.
//!
//! Each request runs on a thread of its own and is answered once, after any
//! `$/progress` about it. `$/cancelRequest` stops a request that has not
//! changed anything yet; it is then answered with `RpcError::CANCELLED`.
//! Every method is an action of [`crate::actions`], as its command runs it.
//! A repair is noted in the diagnostics as the `clanka doctor` command it is.
//!
//! Companions are opened the first time a request names one and kept open,
//! caught up with the disk before each request. stdout carries nothing but
//! the protocol. The server ends when stdin does.

use crate::actions;
use anyhow::Result;
use clanka::diagnostics::error_code;
use clanka::setup::{self, Config, Embedding, Paths, SharedEmbedder};
use clanka_core::Companion;
use clanka_core::diagnostics::{Event, ms_since};
use clanka_core::doctor::REINTERPRET_BATCH;
use clanka_core::snapshot::Reason;
use clanka_core::soul::Soul;
use clanka_protocol::model::{
    Frozen, ModelFetched, Redigested, Reembedded, Reread, Snapshot, TidyReport, Updated,
};
use clanka_protocol::{
    CANCEL, Cancel, CheckFacts, Delete, DeletePlan, DoRollback, EmbeddingDownload, EmbeddingState,
    Empty, EndSession, Eval, Export, ExportRemove, Freeze, GetDetail, GetOverview, Greeting, Hello,
    HermesRestart, Id, Import, Init, List, Log, LoreForget, LoreLintAll, LoreList, LoreNew,
    LoreNotes, LoreRedigest, LoreSet, LoreShow, LoreStrike, LoreStrikeBy, Memories, Message,
    Method, PROGRESS, PROTOCOL, PlanRestore, PlanRollback, Progress, Recall, Reembed, Reinterpret,
    RemoveSnapshot, Restore, RpcError, Snapshots, SoulContinue, SoulDraft, SoulFork, SoulGuide,
    SoulLint, SoulPersona, SoulRead, SoulUpdate, SoulWrite, TakeSnapshot, Tics, Tidy, TidyOrder,
    Unfreeze,
};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use uuid::Uuid;

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod common;
#[cfg(test)]
mod tests;

pub type Open = Box<dyn Fn(&Path) -> Result<Companion> + Send + Sync>;
/// The name of the model a companion re-reads its memories on, if it has one.
pub type ModelName = Box<dyn Fn(Uuid) -> Option<String> + Send + Sync>;
/// Rebuilds a companion's vectors on the model config.toml names
/// (`Companion::reembed`), with the progress that can stop it.
pub type Rebuild =
    Box<dyn Fn(&Path, &mut dyn FnMut(usize, usize) -> bool) -> Result<Companion> + Send + Sync>;
/// Takes a snapshot of a companion's database without opening it
/// (`actions::take_snapshot`).
pub type TakeOne = Box<dyn Fn(Uuid, Reason) -> Result<Option<Snapshot>> + Send + Sync>;
/// The ID of the embedding model config.toml names now, if it loads.
pub type EmbedderName = Box<dyn Fn() -> Option<String> + Send + Sync>;
type Handles = Mutex<HashMap<Uuid, Arc<Mutex<Companion>>>>;

/// The companions of this machine, as `clanka rpc` serves them.
pub struct Machine {
    paths: Paths,
    /// A soul.md the command line named (`rpc --soul`): served from wherever it
    /// is, and made its database when it has none, as a command asks for it.
    given: Option<PathBuf>,
    /// What became of the command of the Blood `clanka` this serves, when it
    /// serves one (`rpc --cli`): `main` notes that, so no method notes itself.
    command: Option<Mutex<Result<bool>>>,
    /// Opens a companion without a model, for reads and the repairs that need none.
    open: Open,
    opened: Handles,
    model: ModelName,
    /// Opens a companion on its model, to re-read memories. A second handle,
    /// so a read never waits behind a call to the model.
    on_model: Open,
    rereaders: Handles,
    /// A kept handle embedding with another model is opened again.
    embedder: EmbedderName,
    /// Fetches the embedding model's files; `serve` gives it the real one.
    fetch: Box<actions::Fetch>,
    /// Held across a download: two at once would write the same `.part` file.
    fetching: Mutex<()>,
    /// What `doctor.reembed` runs; `serve` gives it the opener's model.
    reembed: Rebuild,
    /// What `doctor.snapshot` and tidy take; `serve` gives it the key store.
    snapshot: TakeOne,
    /// Whether the clanka plugin for Hermes is installed here.
    hermes: Box<dyn Fn() -> bool + Send + Sync>,
    /// What `hermes.restart` runs; `serve` gives it the real gateway.
    restart: Box<dyn Fn() -> Result<Vec<String>> + Send + Sync>,
    /// Where what no companion does is noted: lore writes and drafts.
    log: clanka::diagnostics::Log,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn missing(message: impl Into<String>) -> anyhow::Error {
    RpcError::new(RpcError::NOT_FOUND, message).into()
}

/// The request being answered: where its progress goes, and whether it was
/// cancelled.
pub struct Request<'a> {
    id: Id,
    cancelled: &'a AtomicBool,
    out: &'a Out,
}

impl Request<'_> {
    fn progress(&self, message: impl Into<String>) {
        self.progress_of(message, None);
    }

    /// Progress that says how far it is: `done` of a total.
    fn progress_of(&self, message: impl Into<String>, count: Option<(usize, usize)>) {
        let wide = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        let progress = Progress {
            id: self.id.clone(),
            message: message.into(),
            done: count.map(|(done, _)| wide(done)),
            total: count.map(|(_, total)| wide(total)),
        };
        self.out.send(&Message::Notification {
            method: PROGRESS.into(),
            params: serde_json::to_value(progress).expect("progress serializes"),
        });
    }

    /// Stops the request when it was cancelled. Called before anything changes.
    fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::SeqCst) {
            return Err(RpcError::new(RpcError::CANCELLED, "cancelled").into());
        }
        Ok(())
    }
}

/// stdout, one whole line at a time.
pub struct Out(Mutex<Box<dyn Write + Send>>);

impl Out {
    fn send(&self, message: &Message) {
        let mut out = lock(&self.0);
        // A peer that went away ends the server through stdin.
        let _ = writeln!(out, "{}", message.encode()).and_then(|()| out.flush());
    }
}

impl Machine {
    pub fn new(paths: Paths, open: Open, model: ModelName, on_model: Open) -> Self {
        Self {
            paths,
            given: None,
            command: None,
            open,
            opened: Mutex::default(),
            model,
            on_model,
            rereaders: Mutex::default(),
            embedder: Box::new(|| None),
            fetch: Box::new(|_, _, _, _| anyhow::bail!("this server downloads nothing")),
            fetching: Mutex::default(),
            reembed: Box::new(|_, _| anyhow::bail!("this server rebuilds no vectors")),
            snapshot: Box::new(|_, _| anyhow::bail!("this server takes no snapshots")),
            hermes: Box::new(|| false),
            restart: Box::new(|| anyhow::bail!("this server restarts nothing")),
            log: clanka::diagnostics::Log::off(),
        }
    }

    /// The soul.md of companion `id`, loaded; opens no database.
    fn soul_of(&self, id: Uuid) -> Result<(PathBuf, Soul)> {
        let files = self.paths.soul_files()?;
        self.given
            .clone()
            .into_iter()
            .chain(files)
            .find_map(|path| {
                let soul = Soul::load(&path).ok()?;
                (soul.traits.id == id).then_some((path, soul))
            })
            .ok_or_else(|| missing(format!("no companion {id} here")))
    }

    /// The handle to a companion from `kept`, or one `open` makes and `kept`
    /// keeps. One that was never opened has no database, and looking at it
    /// must not make one.
    fn handle(
        &self,
        id: Uuid,
        kept: &Handles,
        open: &Open,
        request: &Request,
    ) -> Result<Arc<Mutex<Companion>>> {
        let held = lock(kept).get(&id).cloned();
        if let Some(handle) = held {
            if !stale(&lock(&handle), (self.embedder)().as_deref()) {
                return Ok(handle);
            }
            // Its persona was edited: `refresh` keeps the soul it opened
            // with, so a new handle sees the edit as one to settle. Or it
            // embeds with a model that is not the vectors' or the setting's:
            // a new handle opens on the setting, or answers that a rebuild is
            // due.
            lock(kept).remove(&id);
        }
        let (soul, name) = self.opened_soul(id)?;
        request.check()?;
        request.progress(format!("Opening {name}"));
        let companion = open(&soul)?;
        Ok(lock(kept)
            .entry(id)
            .or_insert_with(|| Arc::new(Mutex::new(companion)))
            .clone())
    }

    /// The soul.md and name of a companion that has a database: looking at
    /// one never opened must not make one.
    fn opened_soul(&self, id: Uuid) -> Result<(PathBuf, String)> {
        let (soul, loaded) = self.soul_of(id)?;
        let name = loaded.traits.name;
        if self.given.as_ref() != Some(&soul) && !self.paths.data.join(format!("{id}.db")).exists()
        {
            return Err(missing(format!(
                "{name} has never been opened, so it has no memory yet"
            )));
        }
        Ok((soul, name))
    }

    /// Makes sure of the embedding model config.toml names, with progress in
    /// bytes and a cancel that stops the file being fetched.
    fn download(&self, request: &Request) -> Result<ModelFetched> {
        request.check()?;
        // Once another download is through, its files are whole and skipped.
        let _fetching = lock(&self.fetching);
        request.check()?;
        // A message per whole percent, or per MiB when the size is unknown.
        let mut sent = None;
        actions::embedding_download(&self.paths, &*self.fetch, &mut |file, done, total| {
            if request.check().is_err() {
                return false;
            }
            let step = (done * 100).checked_div(total).unwrap_or(done >> 20);
            if sent.as_ref() != Some(&(file.to_owned(), step)) {
                sent = Some((file.to_owned(), step));
                let count = (total > 0).then_some((done, total));
                request.progress_of(format!("Downloading {file}"), count);
            }
            true
        })
    }

    /// `doctor reembed`: the vectors rebuilt on the model config.toml names,
    /// with progress in memories. Kept handles on another model are stale and
    /// open again when next asked for.
    fn reembed(&self, id: Uuid, request: &Request) -> Result<Reembedded> {
        let (soul, name) = self.opened_soul(id)?;
        request.check()?;
        self.noted(Some(id), "doctor reembed", || {
            actions::reembed(
                |progress| (self.reembed)(&soul, progress),
                &mut |done, total| {
                    if request.check().is_err() {
                        return false;
                    }
                    let message = format!("Embedding the memories of {name}");
                    request.progress_of(message, Some((done, total)));
                    true
                },
            )
        })
    }

    /// `clanka tidy` without `--unattended`, through the kept handles.
    fn tidy(&self, order: &TidyOrder, request: &Request) -> Result<TidyReport> {
        let soul = match order.companion {
            Some(id) => Some(self.soul_of(id)?.0),
            None => None,
        };
        let asked = crate::tidy::Asked {
            soul,
            apply: order.apply,
            sleep: order.sleep,
            strike_repeats: order.strike_repeats,
            unattended: false,
        };
        let host = Tidying {
            machine: self,
            request,
            phase: RefCell::default(),
        };
        self.noted(order.companion, "tidy", || {
            actions::tidy(&self.paths, &asked, &host, &self.log)
        })
    }

    /// Runs `read` on a companion that has caught up with the disk.
    fn read<T>(
        &self,
        id: Uuid,
        request: &Request,
        read: impl FnOnce(&Companion) -> Result<T>,
    ) -> Result<T> {
        let handle = self.handle(id, &self.opened, &self.open, request)?;
        let companion = caught_up(id, &handle, &self.opened)?;
        read(&companion)
    }

    /// Runs a repair on a companion that has caught up with the disk, unless
    /// the request was cancelled first.
    fn repair<T>(
        &self,
        id: Uuid,
        request: &Request,
        command: &'static str,
        work: impl FnOnce(&mut Companion) -> Result<T>,
    ) -> Result<T> {
        let handle = self.handle(id, &self.opened, &self.open, request)?;
        let mut companion = caught_up(id, &handle, &self.opened)?;
        request.check()?;
        self.noted_on(&mut companion, command, work)
    }

    /// The name of the model the companion re-reads memories on, or the
    /// refusal that says where to put one.
    fn model_of(&self, id: Uuid, what: &str) -> Result<String> {
        (self.model)(id).ok_or_else(|| {
            actions::refused(format!(
                "no companion model configured to {what}; add a [model] section to {}",
                self.paths.config_file().display()
            ))
        })
    }

    /// Has the companion re-read these memories on its model.
    fn reread(&self, id: Uuid, ids: &[i64], request: &Request) -> Result<Reread> {
        let model = self.model_of(id, "re-read the memories")?;
        if ids.is_empty() || ids.len() > REINTERPRET_BATCH {
            return Err(actions::refused(format!(
                "between 1 and {REINTERPRET_BATCH} memories are re-read at a time"
            )));
        }
        let handle = self.handle(id, &self.rereaders, &self.on_model, request)?;
        let mut companion = caught_up(id, &handle, &self.rereaders)?;
        request.check()?;
        request.progress(format!("Asking {model} to re-read {} memories", ids.len()));
        self.noted_on(&mut companion, "doctor reinterpret", |c| {
            actions::reinterpret(c, ids)
        })
    }

    /// `soul update`: accepts the persona and has the companion re-read its
    /// memories under it, with progress per batch.
    fn update(&self, id: Uuid, request: &Request) -> Result<Updated> {
        let model = self.model_of(id, "re-read the memories")?;
        let handle = self.handle(id, &self.rereaders, &self.on_model, request)?;
        let mut companion = caught_up(id, &handle, &self.rereaders)?;
        request.check()?;
        self.noted_on(&mut companion, "soul update", |c| {
            actions::persona_update(c, &mut |done, of| {
                request.progress(format!("{model} re-read {done} of {of} memories"));
            })
        })
    }

    /// Runs `work`, which no open handle does, and notes it as `command`, of
    /// `companion` when it is about one.
    fn noted<T>(
        &self,
        companion: Option<Uuid>,
        command: &'static str,
        work: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        use clanka_core::diagnostics::Recorder;
        if self.command.is_some() {
            return work();
        }
        let started = std::time::Instant::now();
        let done = work();
        self.log.record(
            companion,
            &Event::Command {
                name: command,
                ms: ms_since(started),
                outcome: if done.is_ok() { "ok" } else { "error" },
                error: done.as_ref().err().map(error_code),
            },
        );
        done
    }

    /// Runs `work` on an open companion and notes it as a `command` event, as
    /// a run of the command itself is noted.
    fn noted_on<T>(
        &self,
        companion: &mut Companion,
        command: &'static str,
        work: impl FnOnce(&mut Companion) -> Result<T>,
    ) -> Result<T> {
        if self.command.is_some() {
            return work(companion);
        }
        let started = std::time::Instant::now();
        let done = work(companion);
        companion.diagnose(&Event::Command {
            name: command,
            ms: ms_since(started),
            outcome: if done.is_ok() { "ok" } else { "error" },
            error: done.as_ref().err().map(error_code),
        });
        done
    }

    /// The world's lore on this machine, as config.toml places it now.
    fn lore(&self) -> Result<clanka_core::Lore> {
        Ok(Config::load(&self.paths)?.lore(&self.paths))
    }

    /// `lore redigest` on the companion's model.
    fn redigest(&self, id: Uuid, entry: &str, request: &Request) -> Result<Redigested> {
        let model = self.model_of(id, "write the digest")?;
        let handle = self.handle(id, &self.rereaders, &self.on_model, request)?;
        let mut companion = caught_up(id, &handle, &self.rereaders)?;
        request.check()?;
        request.progress(format!("Asking {model} to digest {entry}"));
        self.noted_on(&mut companion, "lore redigest", |c| {
            actions::lore_redigest(c, entry)
        })
    }

    /// The answer to one request.
    pub fn answer(&self, method: &str, params: Value, request: &Request) -> Result<Value> {
        fn call<M: Method>(
            params: Value,
            work: impl FnOnce(M::Params) -> Result<M::Result>,
        ) -> Result<Value> {
            let params = serde_json::from_value(params)
                .map_err(|e| RpcError::new(RpcError::INVALID_PARAMS, e.to_string()))?;
            Ok(serde_json::to_value(work(params)?)?)
        }
        let r = request;
        match method {
            Hello::NAME => call::<Hello>(params, |_| {
                Ok(Greeting {
                    protocol: PROTOCOL,
                    clanka: env!("CARGO_PKG_VERSION").into(),
                    os: std::env::consts::OS.into(),
                    arch: std::env::consts::ARCH.into(),
                    hermes: (self.hermes)(),
                })
            }),
            List::NAME => call::<List>(params, |_| match &self.given {
                Some(soul) => Ok(vec![actions::listed(&self.paths, soul)]),
                None => actions::list(&self.paths),
            }),
            GetOverview::NAME => call::<GetOverview>(params, |p| {
                self.read(p.companion, r, |c| {
                    actions::overview(c, (self.model)(p.companion))
                })
            }),
            Memories::NAME => {
                call::<Memories>(params, |p| self.read(p.companion, r, actions::memories))
            }
            GetDetail::NAME => call::<GetDetail>(params, |p| {
                self.read(p.companion, r, |c| actions::detail(c, p.memory))
            }),
            Recall::NAME => call::<Recall>(params, |p| {
                self.read(p.companion, r, |c| actions::recall(c, &p.query))
            }),
            Log::NAME => call::<Log>(params, |p| {
                self.read(p.companion, r, |c| actions::log(c, p.since))
            }),
            CheckFacts::NAME => {
                call::<CheckFacts>(params, |p| self.read(p.companion, r, actions::check_facts))
            }
            Freeze::NAME => call::<Freeze>(params, |p| {
                self.repair(p.companion, r, "doctor freeze", |c| {
                    actions::freeze(c, true)
                })?;
                Ok(Frozen { frozen: true })
            }),
            Unfreeze::NAME => call::<Unfreeze>(params, |p| {
                self.repair(p.companion, r, "doctor unfreeze", |c| {
                    actions::freeze(c, false)
                })?;
                Ok(Frozen { frozen: false })
            }),
            EndSession::NAME => call::<EndSession>(params, |p| {
                self.repair(p.companion, r, "doctor end-session", actions::end_session)
            }),
            DeletePlan::NAME => call::<DeletePlan>(params, |p| {
                self.read(p.companion, r, |c| actions::delete_plan(c, &p.ids))
            }),
            Delete::NAME => call::<Delete>(params, |p| {
                self.repair(p.companion, r, "doctor delete", |c| {
                    actions::delete(c, &p.ids)
                })
            }),
            PlanRollback::NAME => call::<PlanRollback>(params, |p| {
                self.read(p.companion, r, |c| actions::rollback_plan(c, p.to))
            }),
            DoRollback::NAME => call::<DoRollback>(params, |p| {
                self.repair(p.companion, r, "doctor rollback", |c| {
                    actions::rollback(c, p.to, Some(p.seen))
                })
            }),
            Reinterpret::NAME => {
                call::<Reinterpret>(params, |p| self.reread(p.companion, &p.ids, r))
            }
            TakeSnapshot::NAME => call::<TakeSnapshot>(params, |p| {
                // Taken from the file, as an export is, without a handle.
                let (_, name) = self.opened_soul(p.companion)?;
                r.check()?;
                r.progress(format!("Taking a snapshot of {name}"));
                self.noted(Some(p.companion), "doctor snapshot", || {
                    (self.snapshot)(p.companion, Reason::Manual)?
                        .ok_or_else(|| anyhow::anyhow!("no snapshot was taken"))
                })
            }),
            Snapshots::NAME => call::<Snapshots>(params, |p| {
                self.soul_of(p.companion)?;
                actions::snapshots(&self.paths, p.companion)
            }),
            RemoveSnapshot::NAME => call::<RemoveSnapshot>(params, |p| {
                self.soul_of(p.companion)?;
                self.noted(Some(p.companion), "doctor delete-snapshot", || {
                    actions::snapshot_remove(&self.paths, p.companion, &p.snapshot)
                })?;
                Ok(Empty {})
            }),
            PlanRestore::NAME => call::<PlanRestore>(params, |p| {
                self.read(p.companion, r, |c| actions::restore_plan(c, &p.snapshot))
            }),
            Restore::NAME => call::<Restore>(params, |p| {
                let restored = self.repair(p.companion, r, "doctor restore", |c| {
                    actions::restore(&self.paths, c, &p.snapshot)
                });
                // Every handle on the old file is refused at its next refresh;
                // the next request opens the restored one.
                lock(&self.opened).remove(&p.companion);
                lock(&self.rereaders).remove(&p.companion);
                restored
            }),
            SoulLint::NAME => call::<SoulLint>(params, |p| {
                Ok(actions::soul_lint(
                    &self.paths,
                    &self.soul_of(p.companion)?.1,
                ))
            }),
            SoulRead::NAME => call::<SoulRead>(params, |p| {
                actions::file_text(&self.soul_of(p.companion)?.0)
            }),
            SoulWrite::NAME => call::<SoulWrite>(params, |p| {
                let (soul, _) = self.soul_of(p.companion)?;
                actions::soul_write(&self.paths, &soul, p.companion, &p.text, &p.base)
            }),
            SoulPersona::NAME => {
                call::<SoulPersona>(params, |p| Ok(self.soul_of(p.companion)?.1.persona()))
            }
            SoulGuide::NAME => call::<SoulGuide>(params, |_| Ok(crate::soul::guide().into())),
            SoulContinue::NAME => call::<SoulContinue>(params, |p| {
                self.repair(p.companion, r, "soul continue", actions::persona_continue)
            }),
            SoulUpdate::NAME => call::<SoulUpdate>(params, |p| self.update(p.companion, r)),
            SoulFork::NAME => call::<SoulFork>(params, |p| {
                let forked = self.repair(p.companion, r, "soul fork", |c| {
                    actions::fork(&self.paths, c)
                });
                // Archived, or half forked: either way the next request opens
                // what is on disk.
                lock(&self.opened).remove(&p.companion);
                lock(&self.rereaders).remove(&p.companion);
                forked
            }),
            LoreList::NAME => call::<LoreList>(params, |_| actions::lore_list(&self.lore()?)),
            LoreShow::NAME => {
                call::<LoreShow>(params, |p| actions::lore_show(&self.lore()?, &p.entry))
            }
            LoreNew::NAME => call::<LoreNew>(params, |p| {
                self.noted(None, "lore new", || {
                    actions::lore_new(&self.lore()?, &p.entry, p.title)
                })
            }),
            LoreSet::NAME => call::<LoreSet>(params, |p| {
                self.noted(None, "lore set", || {
                    actions::lore_set(&self.lore()?, &p.entry, &p.text, p.base.as_deref())
                })
            }),
            LoreLintAll::NAME => {
                call::<LoreLintAll>(params, |_| actions::lore_lint(&self.paths, &self.lore()?))
            }
            LoreStrike::NAME => call::<LoreStrike>(params, |p| {
                self.noted(None, "lore strike", || {
                    actions::lore_strike(&self.lore()?, &p.entry, &p.line, now())
                })
            }),
            LoreStrikeBy::NAME => call::<LoreStrikeBy>(params, |p| {
                let (_, soul) = self.soul_of(p.companion)?;
                let strike =
                    || actions::lore_strike_by(&self.lore()?, &soul, p.since, now(), p.dry_run);
                if p.dry_run {
                    strike()
                } else {
                    self.noted(None, "lore strike", strike)
                }
            }),
            LoreNotes::NAME => call::<LoreNotes>(params, |p| {
                self.read(p.companion, r, |c| {
                    actions::lore_notes(c, p.entry.as_deref())
                })
            }),
            LoreForget::NAME => call::<LoreForget>(params, |p| {
                self.repair(p.companion, r, "lore forget", |c| {
                    actions::lore_forget(c, p.note)
                })
            }),
            LoreRedigest::NAME => {
                call::<LoreRedigest>(params, |p| self.redigest(p.companion, &p.entry, r))
            }
            SoulDraft::NAME => call::<SoulDraft>(params, |p| {
                self.noted(None, "soul draft", || {
                    actions::draft(
                        &self.paths,
                        &p.name,
                        &p.brief,
                        p.rounds,
                        None,
                        &mut || self.download(r).map(drop),
                        &mut |round| {
                            // Nothing is made until the last round is in.
                            r.check()?;
                            r.progress(match round {
                                actions::Round::Writing { round, of } => {
                                    format!("Writing {}, round {round} of at most {of}", p.name)
                                }
                                actions::Round::Written {
                                    round,
                                    words,
                                    warnings,
                                } => format!("Round {round}: {words} words, {warnings} warnings"),
                            });
                            Ok(())
                        },
                    )
                })
            }),
            EmbeddingState::NAME => {
                call::<EmbeddingState>(params, |_| actions::embedding_state(&self.paths))
            }
            EmbeddingDownload::NAME => call::<EmbeddingDownload>(params, |_| {
                self.noted(None, "embedding", || self.download(r))
            }),
            Reembed::NAME => call::<Reembed>(params, |p| self.reembed(p.companion, r)),
            Init::NAME => call::<Init>(params, |p| {
                self.noted(None, "init", || {
                    actions::init(&self.paths, &p.name, p.body.as_deref(), &mut || {
                        self.download(r).map(drop)
                    })
                })
            }),
            Export::NAME => call::<Export>(params, |p| {
                // Asked for, not a look: one never opened exports too, as
                // `clanka export` does, making its empty database.
                let (soul, loaded) = self.soul_of(p.companion)?;
                let dir = directory(&p.dir)?;
                r.check()?;
                r.progress(format!("Exporting {}", loaded.traits.name));
                self.noted(Some(p.companion), "export", || {
                    actions::export(&self.paths, &soul, &dir)
                })
            }),
            Import::NAME => call::<Import>(params, |p| {
                let dir = directory(&p.dir)?;
                r.check()?;
                // Checked through this server's own open, and not kept.
                let id = Soul::load(&dir.join("soul.md")).ok().map(|s| s.traits.id);
                self.noted(id, "import", || {
                    actions::import(&self.paths, &dir, &self.open, &mut |phase| {
                        r.progress(phase);
                    })
                })
            }),
            ExportRemove::NAME => call::<ExportRemove>(params, |p| {
                actions::export_remove(&self.paths, &directory(&p.dir)?, p.keep)
            }),
            Tidy::NAME => call::<Tidy>(params, |p| self.tidy(&p, r)),
            Eval::NAME => call::<Eval>(params, |p| {
                // The cases are refused before anything opens.
                let cases = actions::eval_cases(&p.cases)?;
                self.read(p.companion, r, |c| {
                    actions::eval(c, &cases, &mut |i, n| {
                        r.check()?;
                        r.progress_of(format!("Case {} of {n}", i + 1), Some((i, n)));
                        Ok(())
                    })
                })
            }),
            Tics::NAME => call::<Tics>(params, |p| {
                let replies: Vec<&str> = p.replies.iter().map(String::as_str).collect();
                Ok(actions::tics(&replies))
            }),
            HermesRestart::NAME => call::<HermesRestart>(params, |_| {
                r.check()?;
                r.progress("Restarting the Hermes gateway");
                self.noted(None, "hermes restart", || {
                    actions::hermes_restart((self.hermes)(), &self.restart)
                })
            }),
            _ => Err(RpcError::new(RpcError::NO_METHOD, format!("no method {method:?}")).into()),
        }
    }
}

/// A directory the app names: absolute, or under `~/`, this user's home. The
/// server's working directory means nothing to the app, so nothing else is.
fn directory(dir: &str) -> Result<PathBuf> {
    if let Some(rest) = dir.strip_prefix("~/") {
        let home = directories::BaseDirs::new()
            .ok_or_else(|| anyhow::anyhow!("no home directory to find {dir} in"))?;
        return Ok(home.home_dir().join(rest));
    }
    match Path::new(dir).is_absolute() {
        true => Ok(PathBuf::from(dir)),
        false => Err(actions::refused(format!(
            "{dir:?} is not a directory here: give an absolute path, or one under ~/"
        ))),
    }
}

/// Tidy as `clanka rpc` runs it: opens through the kept handles, so the
/// stale rules apply, rebuilds on the one loaded model, and sends its
/// progress to the request.
struct Tidying<'a> {
    machine: &'a Machine,
    request: &'a Request<'a>,
    /// What the rebuild's numbers are progress of.
    phase: RefCell<String>,
}

impl crate::tidy::Host for Tidying<'_> {
    fn has_model(&self, _: &Path, id: Uuid) -> Result<bool> {
        Ok((self.machine.model)(id).is_some())
    }

    fn open(&self, _: &Path, id: Uuid, on_model: bool) -> Result<Arc<Mutex<Companion>>> {
        let m = self.machine;
        let (kept, open) = match on_model {
            true => (&m.rereaders, &m.on_model),
            false => (&m.opened, &m.open),
        };
        let handle = m.handle(id, kept, open, self.request)?;
        drop(caught_up(id, &handle, kept)?);
        Ok(handle)
    }

    fn reembed(&self, soul: &Path, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<()> {
        (self.machine.reembed)(soul, progress).map(drop)
    }

    fn snapshot(&self, id: Uuid) -> Result<Option<Snapshot>> {
        (self.machine.snapshot)(id, Reason::Tidy)
    }

    fn going(&self) -> bool {
        self.request.check().is_ok()
    }

    fn phase(&self, doing: &str) {
        doing.clone_into(&mut self.phase.borrow_mut());
        self.request.progress(doing);
    }

    fn progress(&self, done: usize, total: usize) {
        let phase = self.phase.borrow().clone();
        self.request.progress_of(phase, Some((done, total)));
    }
}

/// The companion behind a handle, caught up with the disk.
fn caught_up<'a>(
    id: Uuid,
    handle: &'a Mutex<Companion>,
    kept: &Handles,
) -> Result<MutexGuard<'a, Companion>> {
    let mut companion = lock(handle);
    if let Err(e) = companion.refresh() {
        // Its database was replaced or its soul.md no longer loads: the next
        // request opens it again from what is there.
        lock(kept).remove(&id);
        return Err(e.into());
    }
    Ok(companion)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Whether a kept handle's persona is not the soul.md's on disk any more, or
/// the model it embeds with is not the one its database's vectors came from
/// or the one `configured` (config.toml) names now.
fn stale(companion: &Companion, configured: Option<&str>) -> bool {
    let edited = Soul::load(companion.soul_path())
        .is_ok_and(|soul| soul.traits.id == companion.id() && soul.hash != companion.soul().hash);
    let embeds_with = companion.deps().embedder.model_id();
    let reembedded = companion
        .stored_embedder()
        .is_ok_and(|stored| stored.is_some_and(|m| m != embeds_with));
    let reconfigured = configured.is_some_and(|m| m != embeds_with);
    edited || reembedded || reconfigured
}

/// An error as the app is told it.
fn rpc_error(error: &anyhow::Error) -> RpcError {
    // Its own code, and the whole chain: an RpcError may be the context of
    // the error that caused it.
    if let Some(rpc) = error.downcast_ref::<RpcError>() {
        return RpcError::new(rpc.code, format!("{error:#}"));
    }
    let code = match error.downcast_ref::<clanka_core::Error>() {
        Some(clanka_core::Error::NotFound(_)) => RpcError::NOT_FOUND,
        Some(clanka_core::Error::EmbedderChanged { .. }) => RpcError::REEMBED,
        Some(clanka_core::Error::Cancelled) => RpcError::CANCELLED,
        Some(
            clanka_core::Error::NotFrozen
            | clanka_core::Error::Frozen
            | clanka_core::Error::Archived
            | clanka_core::Error::PersonaUnresolved
            | clanka_core::Error::SessionClosed(_)
            | clanka_core::Error::Seared(_)
            | clanka_core::Error::Lore(_)
            | clanka_core::Error::InUse(_)
            | clanka_core::Error::Invalid(_),
        ) => RpcError::REFUSED,
        _ => RpcError::INTERNAL,
    };
    RpcError::new(code, format!("{error:#}"))
}

/// What the Blood `clanka` sends when its command worked and found something
/// wrong, such as a lint with warnings: only the command knows.
const FOUND: &str = "found";

/// Serves `input` until it ends, answering on `output`.
pub fn serve_on(
    machine: Arc<Machine>,
    input: impl BufRead,
    output: impl Write + Send + 'static,
) -> Result<()> {
    let out = Arc::new(Out(Mutex::new(Box::new(output))));
    let running: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> = Arc::default();
    let mut workers: Vec<std::thread::JoinHandle<()>> = Vec::new();
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match Message::decode(&line) {
            Err((id, error)) => out.send(&Message::Response {
                id: id.unwrap_or(Value::Null),
                outcome: Err(error),
            }),
            Ok(Message::Notification { method, params }) if method == CANCEL => {
                if let Ok(Cancel { id }) = serde_json::from_value(params)
                    && let Some(flag) = lock(&running).get(&id.to_string())
                {
                    flag.store(true, Ordering::SeqCst);
                }
            }
            Ok(Message::Notification { method, .. }) if method == FOUND => {
                if let Some(command) = &machine.command {
                    *lock(command) = Ok(false);
                }
            }
            // Nothing else is sent to the server unasked.
            Ok(Message::Notification { .. } | Message::Response { .. }) => {}
            Ok(Message::Request { id, method, params }) => {
                let cancelled = Arc::new(AtomicBool::new(false));
                lock(&running).insert(id.to_string(), cancelled.clone());
                let (machine, out, running) = (machine.clone(), out.clone(), running.clone());
                workers.push(std::thread::spawn(move || {
                    let request = Request {
                        id: id.clone(),
                        cancelled: &cancelled,
                        out: &out,
                    };
                    let outcome = machine.answer(&method, params, &request).map_err(|e| {
                        let told = rpc_error(&e);
                        if let Some(command) = &machine.command {
                            *lock(command) = Err(e);
                        }
                        told
                    });
                    lock(&running).remove(&id.to_string());
                    out.send(&Message::Response { id, outcome });
                }));
            }
        }
        workers.retain(|worker| !worker.is_finished());
    }
    // Requests already sent finish, so a repair the app asked for before it
    // closed is not half done.
    for worker in workers {
        let _ = worker.join();
    }
    Ok(())
}

/// The embedding model `clanka rpc` has loaded, and which setting it is.
type Slot = Arc<Mutex<Option<(Embedding, SharedEmbedder)>>>;

/// The model `config` names, from `slot` or loaded into it in place of the
/// one there.
fn configured(paths: &Paths, config: &Config, slot: &Slot) -> Result<SharedEmbedder> {
    let embedding = config.embedding.model;
    let kept = lock(slot)
        .as_ref()
        .filter(|(model, _)| *model == embedding)
        .map(|(_, embedder)| embedder.clone());
    if let Some(embedder) = kept {
        return Ok(embedder);
    }
    // Loaded outside the lock: a read waits for no load.
    let embedder = SharedEmbedder::of(paths, embedding)?;
    *lock(slot) = Some((embedding, embedder.clone()));
    Ok(embedder)
}

/// `clanka rpc`: serves this machine's companions on stdin and stdout.
pub fn serve(paths: Paths) -> Result<()> {
    let machine = Arc::new(real(paths)?);
    serve_on(machine, std::io::stdin().lock(), std::io::stdout())
}

/// `clanka rpc --cli`: serves one command of the Blood `clanka`, about the
/// soul.md `given` when it is about one, and says what became of it as `run`
/// does for a command.
pub fn serve_command(paths: Paths, given: Option<PathBuf>) -> Result<bool> {
    let mut machine = real(paths)?;
    machine.given = given;
    machine.command = Some(Mutex::new(Ok(true)));
    let machine = Arc::new(machine);
    serve_on(machine.clone(), std::io::stdin().lock(), std::io::stdout())?;
    let ran = machine.command.as_ref().expect("set above");
    std::mem::replace(&mut *lock(ran), Ok(true))
}

/// The companions of this machine, with its models, keys and gateway.
fn real(paths: Paths) -> Result<Machine> {
    // The embedding model config.toml names loads with the first companion
    // opened, and once. config.toml is read each time, so an edit needs no
    // restart: another `[embedding] model` replaces the loaded one, and the
    // handles on the old one go stale and let it go as they are next asked for.
    let loaded: Slot = Arc::default();
    let opener = |on_model: bool| -> Result<Open> {
        let paths = Paths::get()?;
        let loaded = loaded.clone();
        Ok(Box::new(move |soul: &Path| {
            let config = Config::load(&paths)?;
            let embedder = configured(&paths, &config, &loaded)?;
            let model = match on_model {
                true => config.model_of(soul)?,
                false => None,
            };
            setup::open(&paths, soul, embedder, model.as_ref())
        }))
    };
    let named = Paths::get()?;
    let model: ModelName =
        Box::new(move |id| Config::load(&named).ok()?.model_for(id).map(|m| m.model));
    let mut machine = Machine::new(paths, opener(false)?, model, opener(true)?);
    let setting = Paths::get()?;
    machine.embedder =
        Box::new(move || Some(Config::load(&setting).ok()?.embedding.model.id().to_owned()));
    let (rebuilding, slot) = (Paths::get()?, loaded.clone());
    machine.fetch = Box::new(actions::fetch);
    machine.hermes = Box::new(crate::hermes::plugin_installed);
    machine.restart = Box::new(crate::hermes::restart);
    let snapping = Paths::get()?;
    machine.snapshot = Box::new(move |id, reason| actions::take_snapshot(&snapping, id, reason));
    machine.reembed = Box::new(move |soul, progress| {
        let embedder = configured(&rebuilding, &Config::load(&rebuilding)?, &slot)?;
        setup::reembed(&rebuilding, soul, embedder, progress)
    });
    // A config.toml that doesn't load is for each request to report, as
    // `main` leaves it to the command.
    machine.log = Config::load(&machine.paths).map_or_else(
        |_| clanka::diagnostics::Log::off(),
        |config| clanka::diagnostics::Log::open(&machine.paths, &config),
    );
    Ok(machine)
}
