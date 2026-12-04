//! Draft: a new companion on a machine, its soul.md written from a brief by
//! the machine's model (`clanka soul draft`, without `--writer`). Nothing is
//! made until the last round is in, so Cancel before then leaves nothing.

use super::{client_of, parse, refresh, select_companion, send, show_tab};
use crate::state::{App, CompanionKey, Drafting, MAX_ROUNDS, Purpose, Repair, Tab};
use crate::text;
use clanka_protocol::model::Drafted;
use clanka_protocol::{DraftOrder, RpcError, SoulDraft};
use serde_json::Value;

/// The + on a machine's section: the Draft dialog for that machine.
pub fn begin_draft(app: &mut App, machine: String) {
    app.menu = None;
    if app.drafting.as_ref().is_some_and(|d| d.running.is_some()) {
        return;
    }
    app.drafting = Some(Drafting::new(machine));
}

pub fn set_rounds(app: &mut App, rounds: usize) {
    if let Some(d) = app.drafting.as_mut().filter(|d| d.running.is_none()) {
        d.rounds = rounds.min(MAX_ROUNDS);
    }
}

/// Draft: sends `soul.draft`, and the dialog shows its rounds as they go.
pub fn draft(app: &mut App) {
    let Some(d) = app.drafting.as_ref().filter(|d| d.ready()) else {
        return;
    };
    let order = DraftOrder {
        name: d.name.text.trim().to_owned(),
        brief: d.brief.text.trim().to_owned(),
        rounds: d.rounds.min(MAX_ROUNDS),
    };
    let machine = d.machine.clone();
    let sent = send::<SoulDraft>(app, &machine, &order, Purpose::Draft);
    if let Some(d) = app.drafting.as_mut() {
        match sent {
            Ok(id) => {
                d.running = Some(id);
                d.error = None;
            }
            Err(why) => d.error = Some(why),
        }
    }
}

/// Cancel: stops a draft at work, which makes nothing; else closes the dialog.
pub fn cancel_draft(app: &mut App) {
    let Some(d) = app.drafting.as_ref() else {
        return;
    };
    match d.running {
        Some(id) => {
            let machine = d.machine.clone();
            if let Some(client) = client_of(app, &machine) {
                client.cancel(id);
            }
        }
        None => app.drafting = None,
    }
}

/// How the draft went: a new companion, opened on its Soul tab, or why not.
pub(super) fn answer(app: &mut App, machine: &str, id: u64, outcome: Result<Value, RpcError>) {
    let Some(d) = app
        .drafting
        .as_mut()
        .filter(|d| d.machine == machine && d.running == Some(id))
    else {
        return;
    };
    d.running = None;
    let drafted = match parse::<Drafted>(outcome) {
        Ok(drafted) => drafted,
        Err(why) => {
            d.error = Some(why);
            return;
        }
    };
    let name = d.name.text.trim().to_owned();
    app.drafting = None;
    refresh(app);
    let key = CompanionKey {
        machine: machine.to_owned(),
        companion: drafted.id,
    };
    select_companion(app, key, name.clone());
    if let Some(open) = app.open.as_mut() {
        let lint = &drafted.lint;
        open.repair = Repair::Done {
            summary: format!(
                "Drafted {name} in {}: {}, with {}. It is a draft: read the persona before \
                 anyone talks to it.",
                text::plural(drafted.rounds, "round", "rounds"),
                if lint.valid {
                    "the lint passes"
                } else {
                    "the lint fails"
                },
                text::plural(lint.warnings.len(), "warning", "warnings"),
            ),
            notes: vec![format!("Its soul.md is {}.", drafted.soul)],
        };
    }
    show_tab(app, Tab::Soul);
}
