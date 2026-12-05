//! New companions on a machine. Draft: its soul.md written from a brief by
//! the machine's model; nothing is made until the last round is in, so
//! Cancel before then leaves nothing. New companion: `init`, with the
//! template's persona or one's own.

use super::{client_of, parse, refresh, select_companion, send, show_tab};
use crate::state::{App, CompanionKey, Creating, Drafting, MAX_ROUNDS, Purpose, Repair, Tab};
use crate::text;
use clanka_protocol::model::{Created, Drafted};
use clanka_protocol::{DraftOrder, Init, NewCompanion, RpcError, SoulDraft};
use serde_json::Value;

/// The + on a machine's section: the Draft dialog for that machine.
pub fn begin_draft(app: &mut App, machine: String) {
    app.menu = None;
    app.add_menu = None;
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
            gateway: false,
        };
    }
    show_tab(app, Tab::Soul);
}

// NEW COMPANION

/// + › New companion…: the dialog for that machine.
pub fn begin_new(app: &mut App, machine: String) {
    app.add_menu = None;
    if app.creating.as_ref().is_some_and(|c| c.running.is_some()) {
        return;
    }
    app.creating = Some(Creating::new(machine));
}

/// The template's persona, or one's own.
pub fn set_own(app: &mut App, own: bool) {
    if let Some(c) = app.creating.as_mut().filter(|c| c.running.is_none()) {
        c.own = own;
    }
}

/// Read from a file…: a persona from a file on this Mac, sent as text, so it
/// works for a companion on another machine too.
pub fn read_body(app: &mut App, path: &std::path::Path) {
    let Some(c) = app.creating.as_mut().filter(|c| c.running.is_none()) else {
        return;
    };
    match std::fs::read_to_string(path) {
        Ok(text) => {
            c.body = rune::TextEdit::new(text);
            c.own = true;
            c.error = None;
        }
        Err(e) => c.error = Some(format!("{} could not be read: {e}", path.display())),
    }
}

/// Create: sends `init`, which downloads the embedding model first when it
/// is not there and makes nothing until it is.
pub fn create(app: &mut App) {
    let Some(c) = app.creating.as_ref().filter(|c| c.ready()) else {
        return;
    };
    let order = NewCompanion {
        name: c.name.text.trim().to_owned(),
        body: c.own.then(|| c.body.text.clone()),
    };
    let machine = c.machine.clone();
    let sent = send::<Init>(app, &machine, &order, Purpose::Init);
    if let Some(c) = app.creating.as_mut() {
        match sent {
            Ok(id) => {
                c.running = Some(id);
                c.error = None;
            }
            Err(why) => c.error = Some(why),
        }
    }
}

/// Cancel: stops an `init` still downloading the model, which leaves
/// nothing; else closes the dialog.
pub fn cancel_create(app: &mut App) {
    let Some(c) = app.creating.as_ref() else {
        return;
    };
    match c.running {
        Some(id) => {
            let machine = c.machine.clone();
            if let Some(client) = client_of(app, &machine) {
                client.cancel(id);
            }
        }
        None => app.creating = None,
    }
}

/// The companion made: opened on its Soul tab, or why not.
pub(super) fn created(app: &mut App, machine: &str, id: u64, outcome: Result<Value, RpcError>) {
    let Some(c) = app
        .creating
        .as_mut()
        .filter(|c| c.machine == machine && c.running == Some(id))
    else {
        return;
    };
    c.running = None;
    let made = match parse::<Created>(outcome) {
        Ok(made) => made,
        Err(why) => {
            c.error = Some(why);
            return;
        }
    };
    let name = c.name.text.trim().to_owned();
    app.creating = None;
    super::list_machine(app, machine);
    let key = CompanionKey {
        machine: machine.to_owned(),
        companion: made.id,
    };
    select_companion(app, key, name.clone());
    if let Some(open) = app.open.as_mut() {
        open.repair = Repair::Done {
            summary: format!(
                "Created {name}. Edit its persona here; it has no memory until its first \
                 conversation."
            ),
            notes: vec![format!("Its soul.md is {}.", made.soul)],
            gateway: false,
        };
    }
    show_tab(app, Tab::Soul);
}
