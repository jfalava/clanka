//! The Toolbox: the tools that answer no one companion. Find tics takes a
//! reply pasted in and finds the shapes of sentence a model repeats in it,
//! read by This Mac's `clanka rpc`. Check recall runs a cases file against
//! a companion on its own machine, as `clanka eval` does.

use super::{client_of, send, take};
use crate::machines::THIS_MAC;
use crate::state::{App, Data, Purpose, RecallCheck, Selected, Tics};
use clanka_protocol::{Eval, EvalOrder, Replies, RpcError, Tics as FindTics};
use serde_json::Value;

/// The Toolbox page, from the sidebar's footer or the Clanka menu, as it was left.
pub fn open_toolbox(app: &mut App) {
    app.menu = None;
    super::leave_home(app);
    app.selected = Some(Selected::Toolbox);
    if app.tics.is_none() {
        app.tics = Some(Tics {
            reply: rune::TextEdit::new(""),
            found: Data::default(),
        });
    }
    if app.recall_check.is_none() {
        app.recall_check = Some(recall_check(app));
    }
}

/// Find tics: the reply in the field, one at a time. A reading still out
/// is dropped: the newer one replaces it.
pub fn find_tics(app: &mut App) {
    let old = app.tics.as_mut().and_then(|t| t.found.loading.take());
    if let (Some(old), Some(client)) = (old, client_of(app, THIS_MAC)) {
        client.abandon(old);
    }
    let Some(reply) = app
        .tics
        .as_ref()
        .map(|t| t.reply.text.trim().to_owned())
        .filter(|r| !r.is_empty())
    else {
        return;
    };
    let sent = send::<FindTics>(
        app,
        THIS_MAC,
        &Replies {
            replies: vec![reply],
        },
        Purpose::Tics,
    );
    if let Some(t) = app.tics.as_mut() {
        t.found.asked(sent);
    }
}

pub(super) fn answer(app: &mut App, id: u64, outcome: Result<Value, RpcError>) {
    if let Some(t) = app.tics.as_mut() {
        take(&mut t.found, id, outcome);
    }
}

// CHECK RECALL

/// The companions on `machine` that have a memory to recall from, by name.
pub fn recallable(app: &App, machine: &str) -> Vec<(uuid::Uuid, String)> {
    app.machine(machine)
        .and_then(|m| m.companions.value.as_ref())
        .into_iter()
        .flatten()
        .filter(|l| l.db_bytes.is_some())
        .filter_map(|l| Some((l.id?, l.name.clone()?)))
        .collect()
}

/// Check recall starts on the companion being looked at, when it has a
/// memory, else on This Mac's first that does.
fn recall_check(app: &App) -> RecallCheck {
    let open = app
        .open
        .as_ref()
        .map(|o| o.key.clone())
        .filter(|k| app.ever_opened(k));
    let (machine, companion) = match open {
        Some(k) => (k.machine, Some(k.companion)),
        None => {
            let first = recallable(app, THIS_MAC).first().map(|(id, _)| *id);
            (THIS_MAC.to_owned(), first)
        }
    };
    RecallCheck {
        machine,
        companion,
        cases: rune::TextEdit::new(""),
        report: Data::default(),
        error: None,
    }
}

/// The machine picker: its first companion with a memory, and no report.
pub fn check_on(app: &mut App, machine: String) {
    app.menu = None;
    stop_check(app);
    let first = recallable(app, &machine).first().map(|(id, _)| *id);
    if let Some(c) = app.recall_check.as_mut() {
        (c.machine, c.companion, c.report) = (machine, first, Data::default());
    }
}

pub fn check_companion(app: &mut App, companion: uuid::Uuid) {
    app.menu = None;
    stop_check(app);
    if let Some(c) = app.recall_check.as_mut() {
        (c.companion, c.report) = (Some(companion), Data::default());
    }
}

/// Choose…'s answer: a cases file on this Mac, read into the field.
pub fn cases_from(app: &mut App, path: &std::path::Path) {
    let read = std::fs::read_to_string(path);
    if let Some(c) = app.recall_check.as_mut() {
        match read {
            Ok(text) => (c.cases, c.error) = (rune::TextEdit::new(text), None),
            Err(e) => c.error = Some(format!("{} could not be read: {e}", path.display())),
        }
    }
}

/// Check recall: the cases in the field, against the companion picked. A
/// check still out is stopped: the newer one replaces it.
pub fn check_recall(app: &mut App) {
    stop_check(app);
    let Some((machine, companion, cases)) = app.recall_check.as_ref().and_then(|c| {
        let cases = c.cases.text.trim().to_owned();
        Some((c.machine.clone(), c.companion?, cases)).filter(|(_, _, cases)| !cases.is_empty())
    }) else {
        return;
    };
    let sent = send::<Eval>(
        app,
        &machine,
        &EvalOrder { companion, cases },
        Purpose::Eval,
    );
    if let Some(c) = app.recall_check.as_mut() {
        c.report.asked(sent);
    }
}

/// Stop: asks the check out to stop; the cases run so far are not kept.
pub fn stop_check(app: &mut App) {
    let Some((machine, id)) = app
        .recall_check
        .as_mut()
        .and_then(|c| Some((c.machine.clone(), c.report.loading.take()?)))
    else {
        return;
    };
    if let Some(client) = client_of(app, &machine) {
        client.abandon(id);
    }
}

pub(super) fn checked(app: &mut App, machine: &str, id: u64, outcome: Result<Value, RpcError>) {
    if let Some(c) = app.recall_check.as_mut().filter(|c| c.machine == machine) {
        take(&mut c.report, id, outcome);
    }
}
