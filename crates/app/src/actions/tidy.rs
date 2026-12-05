//! What needs looking after on a machine (the Tidy page): the embedding model
//! its config.toml names, with Download, and tidy's report, with the three
//! buttons that do its chores. Each button asks first.

use super::{client_of, list_machine, load_model, parse, send, take};
use crate::state::{App, Chores, CompanionKey, Data, Purpose, Repair, Selected, Tab, TidyPage};
use crate::text;
use clanka_protocol::model::{ChoreState, ModelFetched, TidyReport};
use clanka_protocol::{EmbeddingDownload, Empty, RpcError, Tidy, TidyOrder};
use serde_json::Value;
use uuid::Uuid;

/// Shows a machine's Tidy page, read again unless it is the one shown.
pub fn select_tidy(app: &mut App, machine: String) {
    app.menu = None;
    super::leave_home(app);
    let shown = Some(Selected::Tidy(machine.clone()));
    let came_back = app.selected != shown;
    app.selected = shown;
    if let Some(page) = app.tidy.as_ref().filter(|p| p.machine == machine) {
        // What was settled elsewhere shows when the page is come back to,
        // unless a run or a download is at work on it.
        if came_back && !page.busy() {
            load_tidy(app);
        }
        return;
    }
    app.tidy = Some(TidyPage::new(machine));
    load_tidy(app);
}

/// Reads the page again: the model and the report, which only looks.
pub fn load_tidy(app: &mut App) {
    let Some(page) = app.tidy.as_mut() else {
        return;
    };
    let machine = page.machine.clone();
    let order = TidyOrder {
        companion: page.companion,
        apply: false,
        sleep: false,
        strike_repeats: false,
    };
    // A run answers with its own report: a look beside it would race it.
    if running_chores(app) {
        load_model(app, &machine);
        return;
    }
    let Some(page) = app.tidy.as_mut() else {
        return;
    };
    let old = page.report.loading.take();
    if let (Some(old), Some(client)) = (old, client_of(app, &machine)) {
        client.abandon(old);
    }
    load_model(app, &machine);
    let sent = send::<Tidy>(app, &machine, &order, Purpose::TidyReport);
    if let Some(page) = app.tidy.as_mut() {
        page.report.asked(sent);
    }
}

/// Whether one of the page's buttons is at work, rather than a download.
fn running_chores(app: &App) -> bool {
    let Some(page) = &app.tidy else {
        return false;
    };
    let Repair::Running { id, .. } = page.status else {
        return false;
    };
    app.machine(&page.machine)
        .and_then(|m| m.client.as_ref())
        .and_then(|c| c.pending(id))
        .is_some_and(|p| matches!(p.purpose, Purpose::TidyRun(_)))
}

/// After a download or a run on `machine`: the open companion on it is read
/// again, since what kept it from opening may be gone.
fn reopen(app: &mut App, machine: &str) {
    if app.open.as_ref().is_some_and(|o| o.key.machine == machine) {
        super::load_companion(app);
    }
}

/// The picker: one companion, or every one and the lore.
pub fn set_tidy_companion(app: &mut App, companion: Option<Uuid>) {
    app.menu = None;
    let Some(page) = app.tidy.as_mut().filter(|p| p.companion != companion) else {
        return;
    };
    page.companion = companion;
    page.report = Data::default();
    load_tidy(app);
}

/// Download or Check: fetches the model's files that are missing or damaged.
pub fn download(app: &mut App) {
    let Some(page) = app.tidy.as_ref().filter(|p| !p.busy()) else {
        return;
    };
    let machine = page.machine.clone();
    let sent = send::<EmbeddingDownload>(app, &machine, &Empty {}, Purpose::Download);
    if let Some(page) = app.tidy.as_mut() {
        page.status = match sent {
            Ok(id) => Repair::running("Downloading the embedding model", id, true),
            Err(why) => Repair::failed("The download did not go through", why),
        };
    }
}

/// One of the three buttons: asks first, with what the report says it will do.
pub fn ask_chores(app: &mut App, chores: Chores) {
    if let Some(page) = app.tidy.as_mut().filter(|p| p.offers(chores)) {
        page.asking = Some(chores);
    }
}

pub fn dismiss_chores(app: &mut App) {
    if let Some(page) = app.tidy.as_mut() {
        page.asking = None;
    }
}

/// The yes: tidy with only the button's flag.
pub fn confirm_chores(app: &mut App) {
    let Some(page) = app.tidy.as_ref() else {
        return;
    };
    let Some(chores) = page.asking.filter(|&c| page.offers(c)) else {
        return;
    };
    let machine = page.machine.clone();
    let order = TidyOrder {
        companion: page.companion,
        apply: chores == Chores::Apply,
        sleep: chores == Chores::Sleep,
        strike_repeats: chores == Chores::Strike,
    };
    let label = match chores {
        Chores::Apply => "Doing the chores",
        Chores::Sleep => "Sleeping on the nights left",
        Chores::Strike => "Striking the repeats",
    };
    let sent = send::<Tidy>(app, &machine, &order, Purpose::TidyRun(chores));
    if let Some(page) = app.tidy.as_mut() {
        page.asking = None;
        page.status = match sent {
            Ok(id) => Repair::running(label, id, true),
            Err(why) => Repair::failed(FAILED, why),
        };
    }
}

/// Cancel on the page's status: the download, or the chores between two.
pub fn cancel_tidy(app: &mut App) {
    let Some(page) = &app.tidy else {
        return;
    };
    if let Repair::Running { id, .. } = page.status {
        let machine = page.machine.clone();
        if let Some(client) = client_of(app, &machine) {
            client.cancel(id);
        }
    }
}

const FAILED: &str = "Tidying did not go through";

/// An answer for the Tidy page of `machine`.
pub(super) fn answer(
    app: &mut App,
    machine: &str,
    id: u64,
    purpose: Purpose,
    outcome: Result<Value, RpcError>,
) {
    let hermes = app
        .machine(machine)
        .is_some_and(crate::state::Machine::hermes);
    let Some(page) = app.tidy.as_mut().filter(|p| p.machine == machine) else {
        return;
    };
    match purpose {
        Purpose::TidyReport => take(&mut page.report, id, outcome),
        Purpose::TidyRun(_) | Purpose::Download => {
            if !matches!(page.status, Repair::Running { id: running, .. } if running == id) {
                return;
            }
            if purpose == Purpose::Download {
                page.status = match parse::<ModelFetched>(outcome) {
                    Ok(m) => Repair::done(text::fetched(&m), Vec::new()),
                    Err(why) => Repair::failed("The download did not go through", why),
                };
                // The model's state, and the report the missing model shaped.
                if matches!(&app.selected, Some(Selected::Tidy(m)) if m == machine) {
                    load_tidy(app);
                } else {
                    load_model(app, machine);
                }
                reopen(app, machine);
                return;
            }
            match parse::<TidyReport>(outcome) {
                Ok(report) => {
                    page.status = ran(&report);
                    // A rebuild always moved the vectors to another model.
                    let rebuilt = report
                        .sections
                        .iter()
                        .flat_map(|s| &s.chores)
                        .any(|c| matches!(c, clanka_protocol::model::Chore::Rebuilt { .. }));
                    if let Repair::Done { gateway, .. } = &mut page.status {
                        *gateway = rebuilt && hermes;
                    }
                    page.report = Data::ready(report);
                }
                Err(why) => page.status = Repair::failed(FAILED, why),
            }
            // A compaction changes the sizes the sidebar shows.
            list_machine(app, machine);
            reopen(app, machine);
        }
        _ => {}
    }
}

/// How a run went: what it did, what is left, and whether it stopped.
pub fn ran(report: &TidyReport) -> Repair {
    let done = report
        .sections
        .iter()
        .flat_map(|s| &s.chores)
        .filter(|c| c.state() == ChoreState::Done)
        .count();
    let mut summary = match done {
        0 => "Nothing was done.".to_owned(),
        n => format!("Done: {}.", text::plural(n, "chore", "chores")),
    };
    let notes = if report.stopped {
        // It did not look at everything, so what is left is not known.
        vec![
            "Stopped partway: the chores done before it stopped stay done. Refresh looks at \
             everything again."
                .to_owned(),
        ]
    } else {
        summary.push_str(&match report.left {
            0 => " Nothing is left.".to_owned(),
            n => format!(" {} left.", text::plural(n, "chore", "chores")),
        });
        Vec::new()
    };
    Repair::done(summary, notes)
}

/// A chore's Go button: the companion's tab that settles it, with the facts
/// never said shown alone when those are the chore.
pub fn go_to_companion(app: &mut App, key: CompanionKey, name: String, tab: Tab, unsaid: bool) {
    super::select_companion(app, key, name);
    if unsaid && let Some(open) = app.open.as_mut() {
        open.filters.unsaid = true;
        open.refilter();
    }
    super::show_tab(app, tab);
}

/// A lore chore's Go button: the machine's Lore page, the entry open.
pub fn go_to_lore(app: &mut App, machine: String, entry: Option<String>) {
    super::select_lore(app, machine);
    if let Some(entry) = entry {
        super::open_entry(app, entry);
    }
}
