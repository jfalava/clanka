//! The doctor's repairs: the switch, the question asked before each, the
//! request it sends, and how it went in the words its command prints.

use super::{client_of, parse, send};
use crate::state::{App, Asking, Data, Purpose, Repair, RepairKind};
use crate::text;
use clanka_protocol::model::{
    Deletion, Ended as EndedSession, Forked, Frozen, LoreNote, ModelFetched, Reembedded, Reread,
    Rollback, Settled, StruckBy, Updated, WriteEntry,
};
use clanka_protocol::{
    Companion, Delete, DeletePlan, DoRollback, EmbeddingDownload, Empty, EndSession, Freeze,
    LoreForget, LoreStrikeBy, MemoriesOf, Method, NoteOf, PlanRollback, Reembed, Reinterpret,
    RollbackOrder, RollbackTo, RpcError, SoulContinue, SoulFork, SoulUpdate, StrikeBy, Unfreeze,
};
use serde_json::Value;

/// Turns repairs on or off for the open companion. Turning them off drops the
/// question being asked and the ticks.
pub fn toggle_doctor(app: &mut App) {
    let Some(open) = app.open.as_mut() else {
        return;
    };
    if !app.doctor.remove(&open.key) {
        app.doctor.insert(open.key.clone());
    } else {
        open.asking = None;
        open.ticked.clear();
    }
}

/// Sends a repair, unless repairs are off or one is already at work.
fn repair<M: Method>(app: &mut App, params: M::Params, kind: RepairKind, label: &str) {
    if app.doctor_on() {
        settle::<M>(app, params, kind, label);
    }
}

/// Sends a repair, a persona choice or a change to the companion's lore,
/// unless one is already at work.
pub(super) fn settle<M: Method>(app: &mut App, params: M::Params, kind: RepairKind, label: &str) {
    let Some(open) = app.open.as_ref().filter(|o| !o.repairing()) else {
        return;
    };
    let (machine, companion) = (open.key.machine.clone(), open.key.companion);
    // A re-read and an update run on the model, and stop when cancelled before
    // the first change; a rebuild stops until the vectors are swapped, and a
    // download keeps the files already whole.
    let cancellable = matches!(
        kind,
        RepairKind::Reread(_)
            | RepairKind::Update
            | RepairKind::Download { .. }
            | RepairKind::Reembed
    );
    let failed = kind.failed();
    let sent = send::<M>(app, &machine, &params, Purpose::Repair(companion, kind));
    if let Some(open) = app.open.as_mut() {
        open.asking = None;
        open.repair = match sent {
            Ok(id) => Repair::running(label, id, cancellable),
            Err(why) => Repair::failed(failed, why),
        };
    }
}

/// The questions asked without the doctor: the persona choices, which leave
/// the memory as it is until one is made, and the Lore tab's.
fn unguarded(asking: &Asking) -> bool {
    matches!(
        asking,
        Asking::Continue
            | Asking::Update
            | Asking::Fork { .. }
            | Asking::Forget { .. }
            | Asking::StrikeBy { .. }
    )
}

/// Rebuild vectors…: asks first, and only with the doctor on, the notice's
/// button too, so whoever rebuilds knows a repair is coming.
pub fn ask_reembed(app: &mut App) {
    if !app.doctor_on() {
        return;
    }
    let Some(open) = app.open.as_ref().filter(|o| !o.repairing()) else {
        return;
    };
    if !app.ever_opened(&open.key) {
        return;
    }
    let machine = open.key.machine.clone();
    // Whether the model must come first, read again for the question.
    super::load_model(app, &machine);
    if let Some(open) = app.open.as_mut() {
        open.asking = Some(Asking::Reembed);
    }
}

/// Download, on a companion that does not open for want of the embedding
/// model. The button is the question.
pub fn download_model(app: &mut App) {
    settle::<EmbeddingDownload>(
        app,
        Empty {},
        RepairKind::Download { rebuild: false },
        "Downloading the embedding model",
    );
}

/// The rebuild itself, once asked, or once the model it needed is here.
pub(super) fn reembed(app: &mut App) {
    let Some(companion) = app.open.as_ref().map(|o| o.key.companion) else {
        return;
    };
    settle::<Reembed>(
        app,
        Companion { companion },
        RepairKind::Reembed,
        "Rebuilding the vectors",
    );
}

pub fn freeze(app: &mut App, on: bool) {
    let Some(open) = &app.open else {
        return;
    };
    let c = Companion {
        companion: open.key.companion,
    };
    if on {
        repair::<Freeze>(app, c, RepairKind::Freeze, "Freezing");
    } else {
        repair::<Unfreeze>(app, c, RepairKind::Unfreeze, "Unfreezing");
    }
}

/// Asks before a persona choice: Continue, Update or Fork. Not behind the
/// doctor, since nothing talks to the companion until one is made, and only
/// for a companion with a memory to settle.
pub fn ask_soul(app: &mut App, asking: Asking) {
    let Some(open) = app.open.as_ref().filter(|o| !o.repairing()) else {
        return;
    };
    if !matches!(
        asking,
        Asking::Continue | Asking::Update | Asking::Fork { .. }
    ) || !app.ever_opened(&open.key)
    {
        return;
    }
    if let Some(open) = app.open.as_mut() {
        open.asking = Some(asking);
    }
}

/// Asks before a repair. Only with repairs on, and not while one is at work.
pub fn ask(app: &mut App, asking: Asking) {
    if !app.doctor_on() || unguarded(&asking) {
        return;
    }
    let Some(open) = app.open.as_mut().filter(|o| !o.repairing()) else {
        return;
    };
    let companion = open.key.companion;
    let machine = open.key.machine.clone();
    let plan = match &asking {
        Asking::Delete { ids, .. } => Some(send::<DeletePlan>(
            app,
            &machine,
            &MemoriesOf {
                companion,
                ids: ids.clone(),
            },
            Purpose::DeletePlan(companion),
        )),
        Asking::Rollback { entry, .. } => Some(send::<PlanRollback>(
            app,
            &machine,
            &RollbackTo {
                companion,
                to: entry.created_at,
            },
            Purpose::RollbackPlan(companion),
        )),
        _ => None,
    };
    let mut asking = asking;
    match (&mut asking, plan) {
        (Asking::Delete { plan, .. }, Some(sent)) => plan.asked(sent),
        (Asking::Rollback { plan, .. }, Some(sent)) => plan.asked(sent),
        _ => {}
    }
    if let Some(open) = app.open.as_mut() {
        open.asking = Some(asking);
    }
}

pub fn ask_delete(app: &mut App, ids: Vec<i64>) {
    ask(
        app,
        Asking::Delete {
            ids,
            plan: Data::default(),
        },
    );
}

pub fn ask_rollback(app: &mut App, entry: WriteEntry) {
    ask(
        app,
        Asking::Rollback {
            entry,
            plan: Data::default(),
            typed: rune::TextEdit::new(""),
        },
    );
}

/// Drops the question; a plan still being worked out is cancelled.
pub fn dismiss(app: &mut App) {
    let Some(open) = app.open.as_mut() else {
        return;
    };
    let machine = open.key.machine.clone();
    let pending = match open.asking.take() {
        Some(Asking::Delete { plan, .. }) => plan.loading,
        Some(Asking::Rollback { plan, .. }) => plan.loading,
        Some(Asking::StrikeBy { plan, .. }) => plan.loading,
        _ => None,
    };
    if let (Some(id), Some(client)) = (pending, client_of(app, &machine)) {
        client.abandon(id);
    }
}

/// The yes to the question asked: the repair it was about.
pub fn confirm(app: &mut App) {
    if !app.confirmable() {
        return;
    }
    let Some(open) = app.open.as_ref() else {
        return;
    };
    let companion = open.key.companion;
    match &open.asking {
        Some(Asking::EndSession) => {
            repair::<EndSession>(
                app,
                Companion { companion },
                RepairKind::EndSession,
                "Ending",
            );
        }
        Some(Asking::Delete { ids, .. }) => {
            let ids = ids.clone();
            let label = format!("Deleting {}", text::plural(ids.len(), "memory", "memories"));
            repair::<Delete>(
                app,
                MemoriesOf {
                    companion,
                    ids: ids.clone(),
                },
                RepairKind::Delete(ids),
                &label,
            );
        }
        Some(Asking::Reread { ids }) => {
            let ids = ids.clone();
            let label = format!(
                "Re-reading {}",
                text::plural(ids.len(), "memory", "memories")
            );
            repair::<Reinterpret>(
                app,
                MemoriesOf {
                    companion,
                    ids: ids.clone(),
                },
                RepairKind::Reread(ids.len()),
                &label,
            );
        }
        Some(Asking::Rollback { entry, plan, .. }) => {
            let (to, seen) = (entry.created_at, plan.value.as_ref().map_or(0, |p| p.seen));
            let label = format!("Rolling back to {} UTC", text::utc(to));
            repair::<DoRollback>(
                app,
                RollbackOrder {
                    companion,
                    to,
                    seen,
                },
                RepairKind::Rollback(to),
                &label,
            );
        }
        Some(Asking::Continue) => settle::<SoulContinue>(
            app,
            Companion { companion },
            RepairKind::Continue,
            "Continuing under the new persona",
        ),
        Some(Asking::Update) => settle::<SoulUpdate>(
            app,
            Companion { companion },
            RepairKind::Update,
            "Re-reading the memories under the new persona",
        ),
        Some(Asking::Fork { .. }) => {
            settle::<SoulFork>(app, Companion { companion }, RepairKind::Fork, "Forking")
        }
        Some(Asking::Forget { note }) => {
            let note = note.id;
            settle::<LoreForget>(
                app,
                NoteOf { companion, note },
                RepairKind::Forget,
                &format!("Forgetting note {note}"),
            )
        }
        Some(Asking::Reembed) => {
            let downloads = app
                .machine(&open.key.machine)
                .and_then(|m| m.rebuild_downloads());
            if downloads == Some(true) {
                settle::<EmbeddingDownload>(
                    app,
                    Empty {},
                    RepairKind::Download { rebuild: true },
                    "Downloading the embedding model",
                );
            } else {
                reembed(app);
            }
        }
        Some(Asking::StrikeBy { since, .. }) => {
            let since = *since;
            settle::<LoreStrikeBy>(
                app,
                StrikeBy {
                    companion,
                    since,
                    dry_run: false,
                },
                RepairKind::StrikeBy,
                "Striking the lines it added",
            )
        }
        None => {}
    }
}

/// Stops the repair at work, when it is one that can stop: a re-read.
pub fn cancel_repair(app: &mut App) {
    let Some(open) = &app.open else {
        return;
    };
    if let Repair::Running {
        id,
        cancellable: true,
        ..
    } = open.repair
    {
        let machine = open.key.machine.clone();
        if let Some(client) = client_of(app, &machine) {
            client.cancel(id);
        }
    }
}

/// How a repair went, in the words its `clanka doctor` command prints.
pub(super) fn repaired(kind: &RepairKind, outcome: Result<Value, RpcError>) -> Repair {
    let done = |summary: String, notes: Vec<String>| Repair::Done { summary, notes };
    let result = match kind {
        RepairKind::Freeze | RepairKind::Unfreeze => parse::<Frozen>(outcome).map(|f| {
            done(
                if f.frozen {
                    "Frozen: nothing writes to this memory until you unfreeze.".into()
                } else {
                    "Unfrozen: conversations write to this memory again.".into()
                },
                Vec::new(),
            )
        }),
        RepairKind::EndSession => {
            parse::<EndedSession>(outcome).map(|e| done(text::ended_summary(&e).into(), Vec::new()))
        }
        RepairKind::Delete(ids) => parse::<Deletion>(outcome).map(|d| {
            let (summary, notes) = text::deleted_summary(ids.len(), &d);
            done(summary, notes)
        }),
        RepairKind::Reread(count) => parse::<Reread>(outcome).map(|r| {
            done(
                format!(
                    "Re-read {} of {}.",
                    r.rewritten,
                    text::plural(*count, "memory", "memories")
                ),
                r.refused,
            )
        }),
        RepairKind::Rollback(to) => parse::<Rollback>(outcome).map(|r| {
            let notes = if r.kept_seared.is_empty() {
                Vec::new()
            } else {
                vec![format!(
                    "Seared memories are never rolled back; left as they are: {}.",
                    text::numbers(&r.kept_seared)
                )]
            };
            done(
                format!(
                    "Rolled back to {} UTC: {}.",
                    text::utc(*to),
                    text::rollback_summary(&r)
                ),
                notes,
            )
        }),
        RepairKind::Continue => parse::<Settled>(outcome).map(|s| {
            done(
                if s.changed {
                    "Continued under the new persona: the memories stay as they were felt. \
                     Anything that has it open takes up the new persona on its next turn."
                        .into()
                } else {
                    "The persona had not changed; nothing to do.".into()
                },
                Vec::new(),
            )
        }),
        RepairKind::Update => parse::<Updated>(outcome).map(|u| {
            let notes = if u.frozen {
                vec!["It is still frozen, as it was before the update.".into()]
            } else {
                Vec::new()
            };
            done(
                if u.changed {
                    format!(
                        "Updated: {} re-read under the new persona in {}.",
                        text::plural(u.rewritten, "memory", "memories"),
                        text::plural(u.model_calls, "model call", "model calls")
                    )
                } else {
                    "The persona had not changed; nothing to do.".into()
                },
                notes,
            )
        }),
        RepairKind::Forget => parse::<LoreNote>(outcome).map(|n| {
            let notes = match &n.released {
                Some(line) => vec![format!(
                    "It was released: its line [{}] stays in {}'s ledger. Strike it on the \
                     machine's Lore page.",
                    text::short_id(line),
                    n.entry
                )],
                None => Vec::new(),
            };
            done(
                format!("Forgot note {} on {}: {}", n.id, n.entry, n.text),
                notes,
            )
        }),
        RepairKind::StrikeBy => parse::<StruckBy>(outcome).map(|s| {
            done(
                format!(
                    "Struck {} from the lore. Each stays in its ledger with your strike after it.",
                    text::plural(s.struck, "line", "lines")
                ),
                Vec::new(),
            )
        }),
        RepairKind::Download { .. } => {
            parse::<ModelFetched>(outcome).map(|m| done(text::fetched(&m), Vec::new()))
        }
        RepairKind::Reembed => parse::<Reembedded>(outcome).map(|r| {
            done(
                format!(
                    "Rebuilt the vectors of {} with {}.",
                    text::plural(r.memories, "memory", "memories"),
                    r.model
                ),
                vec![
                    "Restart anything that has it open, such as a Hermes gateway or an MCP \
                     server: until then its turns fail."
                        .into(),
                ],
            )
        }),
        RepairKind::Fork => parse::<Forked>(outcome).map(|f| {
            done(
                format!(
                    "Forked: {} is archived and read-only, and the soul.md now starts this \
                     companion with no memories. Restart anything that has it open.",
                    f.archived
                ),
                Vec::new(),
            )
        }),
    };
    result.unwrap_or_else(|why| Repair::failed(kind.failed(), why))
}
