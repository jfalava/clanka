//! The doctor's repairs: the switch, the question asked before each, the
//! request it sends, and how it went in the words its command prints.

use super::{client_of, parse, send};
use crate::state::{App, Asking, Data, Purpose, Repair, RepairKind};
use crate::text;
use clanka_protocol::model::{
    Deletion, Ended as EndedSession, Frozen, Reread, Rollback, WriteEntry,
};
use clanka_protocol::{
    Companion, Delete, DeletePlan, DoRollback, EndSession, Freeze, MemoriesOf, Method,
    PlanRollback, Reinterpret, RollbackOrder, RollbackTo, RpcError, Unfreeze,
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
    if !app.doctor_on() {
        return;
    }
    let Some(open) = app.open.as_ref().filter(|o| !o.repairing()) else {
        return;
    };
    let (machine, companion) = (open.key.machine.clone(), open.key.companion);
    let cancellable = matches!(kind, RepairKind::Reread(_));
    let sent = send::<M>(app, &machine, &params, Purpose::Repair(companion, kind));
    if let Some(open) = app.open.as_mut() {
        open.asking = None;
        open.repair = match sent {
            Ok(id) => Repair::Running {
                label: label.to_owned(),
                id,
                cancellable,
            },
            Err(why) => Repair::Failed(why),
        };
    }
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

/// Asks before a repair. Only with repairs on, and not while one is at work.
pub fn ask(app: &mut App, asking: Asking) {
    if !app.doctor_on() {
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
        _ => None,
    };
    if let (Some(id), Some(client)) = (pending, client_of(app, &machine)) {
        client.abandon(id);
    }
}

/// The yes to the question asked: the repair it was about.
pub fn confirm(app: &mut App) {
    let Some(open) = app.open.as_ref().filter(|o| o.confirmable()) else {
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
    };
    result.unwrap_or_else(Repair::Failed)
}
