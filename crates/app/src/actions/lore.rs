//! The world's lore on a machine (the Lore page: its entries, the lint, and
//! the changes made there), and a companion's part in it (its Lore tab: its
//! notes, and a strike of what it added). Every change asks first.

use super::{client_of, load, parse, send, take};
use crate::state::{
    App, Asking, Data, LoreAsking, LoreChange, LorePage, Period, Purpose, Repair, Selected,
};
use crate::text;
use clanka_protocol::model::{LoreCreated, LoreNote, Redigested, Struck};
use clanka_protocol::{
    CompanionEntry, Empty, EntryOf, LineOf, LoreLintAll, LoreList, LoreNew, LoreNotes,
    LoreRedigest, LoreShow, LoreStrike, LoreStrikeBy, Method, NewEntry, NotesOf, RpcError,
    StrikeBy,
};
use serde_json::Value;

const FAILED: &str = "The change did not go through";

/// Shows a machine's lore, read again unless it is the one shown.
pub fn select_lore(app: &mut App, machine: String) {
    app.menu = None;
    app.selected = Some(Selected::Lore(machine.clone()));
    if app.lore.as_ref().is_some_and(|p| p.machine == machine) {
        return;
    }
    app.lore = Some(LorePage::new(machine));
    load_lore(app);
}

/// Asks the page's machine for something, into the `Data` `pick` chooses. A
/// request for it still out is cancelled.
fn ask_page<M: Method, T>(
    app: &mut App,
    params: M::Params,
    purpose: Purpose,
    pick: fn(&mut LorePage) -> &mut Data<T>,
) {
    let Some(page) = app.lore.as_mut() else {
        return;
    };
    let machine = page.machine.clone();
    let old = pick(page).loading.take();
    if let (Some(old), Some(client)) = (old, client_of(app, &machine)) {
        client.abandon(old);
    }
    let sent = send::<M>(app, &machine, &params, purpose);
    if let Some(page) = app.lore.as_mut() {
        pick(page).asked(sent);
    }
}

/// Reads the page again: the entries, the lint, and the entry open.
pub fn load_lore(app: &mut App) {
    if app.lore.is_none() {
        return;
    }
    ask_page::<LoreList, _>(app, Empty {}, Purpose::LoreList, |p| &mut p.index);
    ask_page::<LoreLintAll, _>(app, Empty {}, Purpose::LoreLint, |p| &mut p.lint);
    if let Some(entry) = app.lore.as_ref().and_then(|p| p.opened.clone()) {
        load_entry(app, entry);
    }
}

fn load_entry(app: &mut App, entry: String) {
    ask_page::<LoreShow, _>(
        app,
        EntryOf {
            entry: entry.clone(),
        },
        Purpose::LoreEntry(entry),
        |p| &mut p.entry,
    );
}

/// Opens an entry beside the table.
pub fn open_entry(app: &mut App, entry: String) {
    let Some(page) = app.lore.as_mut() else {
        return;
    };
    if page.opened.as_ref() == Some(&entry) {
        return;
    }
    page.opened = Some(entry.clone());
    page.entry.value = None;
    page.entry.error = None;
    load_entry(app, entry);
}

pub fn close_entry(app: &mut App) {
    let Some(page) = app.lore.as_mut() else {
        return;
    };
    page.opened = None;
    let old = page.entry.loading.take();
    page.entry = Data::default();
    let machine = page.machine.clone();
    if let (Some(old), Some(client)) = (old, client_of(app, &machine)) {
        client.abandon(old);
    }
}

/// An entry on `machine` was written from the app: the page reads it again.
pub fn lore_written(app: &mut App, machine: &str) {
    if app.lore.as_ref().is_some_and(|p| p.machine == machine) {
        load_lore(app);
    }
}

/// Asks before a change to the lore. Not while one is at work.
pub fn ask_lore(app: &mut App, asking: LoreAsking) {
    if let Some(page) = app.lore.as_mut().filter(|p| !p.busy()) {
        page.asking = Some(asking);
    }
}

pub fn dismiss_lore(app: &mut App) {
    if let Some(page) = app.lore.as_mut() {
        page.asking = None;
    }
}

/// The yes to the Lore page's question: the change it was about.
pub fn confirm_lore(app: &mut App) {
    enum Order {
        Strike(LineOf),
        New(NewEntry),
        Redigest(CompanionEntry),
    }
    let Some(page) = app.lore.as_ref().filter(|p| p.confirmable()) else {
        return;
    };
    let machine = page.machine.clone();
    let order = match &page.asking {
        Some(LoreAsking::Strike { entry, line }) => Order::Strike(LineOf {
            entry: entry.clone(),
            line: line.id.to_string(),
        }),
        Some(LoreAsking::New { id, title }) => Order::New(NewEntry {
            entry: id.text.trim().to_owned(),
            title: Some(title.text.trim().to_owned()).filter(|t| !t.is_empty()),
        }),
        Some(LoreAsking::Redigest {
            entry,
            companion: Some(companion),
        }) => Order::Redigest(CompanionEntry {
            companion: *companion,
            entry: entry.clone(),
        }),
        _ => return,
    };
    let (sent, label) = match order {
        Order::Strike(p) => {
            let label = format!("Striking a line from {}", p.entry);
            let purpose = Purpose::LoreChange(LoreChange::Strike);
            (send::<LoreStrike>(app, &machine, &p, purpose), label)
        }
        Order::New(p) => {
            let label = format!("Creating {}", p.entry);
            let purpose = Purpose::LoreChange(LoreChange::New(p.entry.clone()));
            (send::<LoreNew>(app, &machine, &p, purpose), label)
        }
        Order::Redigest(p) => {
            let label = format!("Writing a new digest of {}", p.entry);
            let purpose = Purpose::LoreChange(LoreChange::Redigest);
            (send::<LoreRedigest>(app, &machine, &p, purpose), label)
        }
    };
    if let Some(page) = app.lore.as_mut() {
        page.asking = None;
        page.status = match sent {
            Ok(id) => Repair::Running {
                label,
                id,
                cancellable: false,
            },
            Err(why) => Repair::failed(FAILED, why),
        };
    }
}

/// An answer for the Lore page of `machine`.
pub(super) fn answer(
    app: &mut App,
    machine: &str,
    id: u64,
    purpose: Purpose,
    outcome: Result<Value, RpcError>,
) {
    let Some(page) = app.lore.as_mut().filter(|p| p.machine == machine) else {
        return;
    };
    match purpose {
        Purpose::LoreList => take(&mut page.index, id, outcome),
        Purpose::LoreLint => take(&mut page.lint, id, outcome),
        Purpose::LoreEntry(entry) if page.opened.as_ref() == Some(&entry) => {
            take(&mut page.entry, id, outcome)
        }
        Purpose::LoreChange(change) => {
            if !matches!(page.status, Repair::Running { id: running, .. } if running == id) {
                return;
            }
            page.status = changed(&change, outcome);
            if let (LoreChange::New(entry), Repair::Done { .. }) = (&change, &page.status) {
                page.opened = Some(entry.clone());
                page.entry = Data::default();
            }
            load_lore(app);
        }
        _ => {}
    }
}

/// How a change went, in the words its `clanka lore` command prints.
fn changed(change: &LoreChange, outcome: Result<Value, RpcError>) -> Repair {
    let done = |summary: String, notes: Vec<String>| Repair::Done { summary, notes };
    let result = match change {
        LoreChange::Strike => parse::<Struck>(outcome).map(|s| {
            done(
                format!(
                    "Struck [{}]: {} It stays in the ledger with your strike after it.",
                    s.line.short, s.line.text
                ),
                Vec::new(),
            )
        }),
        LoreChange::New(entry) => parse::<LoreCreated>(outcome).map(|c| {
            let notes = if c.git {
                Vec::new()
            } else {
                vec![
                    "The lore is not a git repository, or git is not installed: changes to it \
                     are not kept on record."
                        .into(),
                ]
            };
            done(format!("Created {entry} at {}.", c.path), notes)
        }),
        LoreChange::Redigest => parse::<Redigested>(outcome).map(|r| {
            done(
                if r.digest {
                    "The entry has a new digest.".into()
                } else {
                    "No digest: the entry has no lines to fold, is sealed, or the digest was \
                     refused."
                        .into()
                },
                Vec::new(),
            )
        }),
    };
    result.unwrap_or_else(|why| Repair::failed(FAILED, why))
}

// THE COMPANION'S LORE TAB

/// The open companion's notes on the lore, newest first.
pub fn load_notes(app: &mut App) {
    let Some(open) = &app.open else {
        return;
    };
    let companion = open.key.companion;
    load::<LoreNotes, _>(
        app,
        NotesOf {
            companion,
            entry: None,
        },
        Purpose::Notes(companion),
        |o| &mut o.notes,
    );
}

pub fn set_strike_period(app: &mut App, period: Period) {
    app.menu = None;
    if let Some(open) = app.open.as_mut() {
        open.strike_period = period;
    }
}

/// Strike…: asks first, with how many lines it would hide, counted by a dry run.
pub fn ask_strike_by(app: &mut App) {
    let Some(open) = app.open.as_ref().filter(|o| !o.repairing()) else {
        return;
    };
    if !app.ever_opened(&open.key) {
        return;
    }
    let (machine, companion, period) = (
        open.key.machine.clone(),
        open.key.companion,
        open.strike_period,
    );
    let since = period.since(text::now_ms()).unwrap_or(0);
    let sent = send::<LoreStrikeBy>(
        app,
        &machine,
        &StrikeBy {
            companion,
            since,
            dry_run: true,
        },
        Purpose::StrikePlan(companion),
    );
    let mut plan = Data::default();
    plan.asked(sent);
    if let Some(open) = app.open.as_mut() {
        open.asking = Some(Asking::StrikeBy {
            since,
            period,
            plan,
        });
    }
}

/// Forget…: asks before a note goes for good.
pub fn ask_forget(app: &mut App, note: LoreNote) {
    let Some(open) = app.open.as_ref().filter(|o| !o.repairing()) else {
        return;
    };
    if !app.ever_opened(&open.key) {
        return;
    }
    if let Some(open) = app.open.as_mut() {
        open.asking = Some(Asking::Forget { note });
    }
}
