//! What the app asks `clanka rpc` and what it does with the answers. Every
//! request goes out from here, and `poll` hands every answer back here.

use crate::editor::{self, Target};
use crate::machines::{self, INSTALL, THIS_MAC};
use crate::prefs::{Appearance, Palette};
use crate::rpc::{Client, Ended, Event};
use crate::state::{
    Adding, App, Asking, CompanionKey, Data, Link, Machine, Open, Period, Purpose, Repair,
    RepairKind, Selected, SettingsTab, Tab,
};
use crate::text;
use clanka_protocol::model::Forked;
use clanka_protocol::{
    CheckFacts, Companion, EmbeddingState, Empty, GetDetail, GetOverview, Greeting, Hello, List,
    Log, Memories, MemoryOf, Method, PROTOCOL, Query, Recall, RpcError, Since, SoulGuide, SoulLint,
    SoulPersona, Tidy, TidyOrder,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Arc;

mod doctor;
mod draft;
mod lore;
mod moving;
mod tics;
mod tidy;
mod transfer;
use doctor::repaired;
pub use doctor::*;
pub use draft::*;
pub use lore::*;
pub use moving::*;
pub use tics::*;
pub use tidy::*;
pub use transfer::*;

// CONNECTIONS

/// The window is ready: reads the machines kept and connects to every one.
pub fn start(app: &mut App) {
    app.live = true;
    app.prefs_file = crate::prefs::file();
    if let Some(file) = &app.prefs_file {
        app.prefs = crate::prefs::load(file);
    }
    if let Some(handle) = &app.menu_bar {
        handle.set_color_scheme(app.prefs.appearance.scheme());
    }
    app.editor_field = rune::TextEdit::new(app.prefs.editor.clone().unwrap_or_default());
    app.machines_file = machines::machines_file();
    app.edits_dir = app
        .machines_file
        .as_ref()
        .and_then(|f| f.parent())
        .map(|dir| dir.join("edits"));
    if let Some(file) = &app.machines_file {
        for target in machines::load(file) {
            if app.machine(&target).is_none() {
                app.machines.push(Machine::new(target, true));
            }
        }
    }
    let names: Vec<String> = app.machines.iter().map(|m| m.name.clone()).collect();
    for name in names {
        connect(app, &name);
    }
    crate::update::check(app);
}

/// Starts `clanka rpc` for a machine, on this Mac or over SSH, replacing any
/// connection it had. Only a live app does: a scene's or a test's starts nothing.
pub fn connect(app: &mut App, name: &str) {
    if !app.live {
        return;
    }
    let waker = app.waker.clone().unwrap_or_else(|| Arc::new(|| {}));
    let remote = app.machine(name).is_some_and(|m| m.remote);
    let path = if remote { app.shell_path() } else { None };
    let Some(machine) = app.machine_mut(name) else {
        return;
    };
    let command = if remote {
        Ok(machines::remote_command(name, path.as_deref()))
    } else {
        machines::local_command()
    };
    match command.and_then(|command| Client::spawn(command, waker)) {
        Ok(client) => attach(app, name, client),
        Err(why) => {
            machine.client = None;
            machine.link = Link::Failed(why);
        }
    }
}

/// Puts a client on a machine and greets the other end.
pub fn attach(app: &mut App, name: &str, mut client: Client<crate::state::Purpose>) {
    let Some(machine) = app.machine_mut(name) else {
        return;
    };
    client.send::<Hello>(&Empty {}, Purpose::Hello);
    machine.client = Some(client);
    machine.link = Link::Connecting;
    machine.companions.loading = None;
}

/// Why a machine's `clanka rpc` ended before or after it greeted the app.
pub fn failure(name: &str, ended: &Ended, greeted: bool) -> String {
    let mut why = String::new();
    if !greeted && name != THIS_MAC && ended.status == Some(255) {
        // 255 is ssh's own failure: it never reached the machine's clanka.
        why.push_str(&format!(
            "SSH did not connect to {name}. Run `ssh {name}` in Terminal. It must connect \
             without a password or a host key prompt.\n\n"
        ));
    } else if !greeted && ended.without_rpc() {
        let there = if name == THIS_MAC {
            "on this Mac"
        } else {
            "there"
        };
        why.push_str(&format!(
            "The clanka on {name} is missing or too old for the app. Run `clanka upgrade` \
             {there}. To install it, run `{INSTALL}`.\n\n"
        ));
    } else if greeted {
        why.push_str("The connection to clanka rpc closed.\n");
    }
    why.push_str(&ended.describe());
    why
}

/// What to say when the two ends speak different protocols, and which one to upgrade.
/// Shown after the machine's name, so it never repeats it.
pub fn mismatch(name: &str, greeting: &Greeting) -> String {
    let version = &greeting.clanka;
    if greeting.protocol < PROTOCOL {
        let there = if name == THIS_MAC {
            "on this Mac"
        } else {
            "there"
        };
        format!(
            "Its clanka ({version}) is older than this app. Run `clanka upgrade` {there}, \
             then Try Again."
        )
    } else {
        format!(
            "Its clanka ({version}) is newer than this app. Update the app with Check for \
             Updates… in the Clanka menu."
        )
    }
}

/// Takes in what every connection sent. True when anything shown changed.
pub fn poll(app: &mut App) -> bool {
    let mut changed = crate::update::poll(app);
    changed |= crate::editor::poll(app);
    changed |= moving::poll_move(app);
    crate::menu::sync(app);
    for i in 0..app.machines.len() {
        let Some(client) = app.machines[i].client.as_mut() else {
            continue;
        };
        let (moved, events) = client.drain();
        changed |= moved;
        let name = app.machines[i].name.clone();
        for event in events {
            answer(app, &name, event);
        }
        follow(app, &name);
    }
    changed
}

/// Keeps the last progress about each repair at work on `machine` with it,
/// for its status box.
fn follow(app: &mut App, machine: &str) {
    let Some(client) = app
        .machines
        .iter()
        .find(|m| m.name == machine)
        .and_then(|m| m.client.as_ref())
    else {
        return;
    };
    let mut statuses = Vec::new();
    if let Some(open) = app.open.as_mut().filter(|o| o.key.machine == machine) {
        statuses.push(&mut open.repair);
    }
    if let Some(page) = app.lore.as_mut().filter(|p| p.machine == machine) {
        statuses.push(&mut page.status);
    }
    if let Some(page) = app.tidy.as_mut().filter(|p| p.machine == machine) {
        statuses.push(&mut page.status);
    }
    for status in statuses {
        if let Repair::Running { id, progress, .. } = status {
            *progress = client.pending(*id).and_then(|p| p.progress.clone());
        }
    }
}

pub fn parse<T: DeserializeOwned>(outcome: Result<Value, RpcError>) -> Result<T, String> {
    match outcome {
        Ok(value) => serde_json::from_value(value)
            .map_err(|e| format!("clanka rpc answered something this app does not read: {e}")),
        Err(error) if error.code == RpcError::CANCELLED => {
            Err("Cancelled before anything changed.".into())
        }
        Err(error) => Err(error.message),
    }
}

/// The companion being looked at, when it is `companion` on `machine`.
fn open_on<'a>(app: &'a mut App, machine: &str, companion: uuid::Uuid) -> Option<&'a mut Open> {
    app.open
        .as_mut()
        .filter(|o| o.key.machine == machine && o.key.companion == companion)
}

/// Stores an answer in `data` when it is the one `data` waits for.
fn take<T: DeserializeOwned>(data: &mut Data<T>, id: u64, outcome: Result<Value, RpcError>) {
    if data.loading == Some(id) {
        data.got(parse(outcome));
    }
}

fn answer(app: &mut App, name: &str, event: Event<Purpose>) {
    let (id, purpose, outcome) = match event {
        Event::Closed(ended) => {
            let Some(machine) = app.machine_mut(name) else {
                return;
            };
            machine.client = None;
            machine.link = match &machine.link {
                Link::Mismatch(why) => Link::Mismatch(why.clone()),
                Link::Connected(_) => Link::Failed(failure(name, &ended, true)),
                _ => Link::Failed(failure(name, &ended, false)),
            };
            return;
        }
        Event::Answer {
            id,
            purpose,
            outcome,
        } => (id, purpose, outcome),
    };
    match purpose {
        Purpose::Hello => {
            let Some(machine) = app.machine_mut(name) else {
                return;
            };
            match parse::<Greeting>(outcome) {
                Ok(greeting) if greeting.protocol != PROTOCOL => {
                    machine.link = Link::Mismatch(mismatch(name, &greeting));
                    // Closing its stdin ends `clanka rpc`; nothing more is asked.
                    machine.client = None;
                }
                Ok(greeting) => {
                    machine.link = Link::Connected(greeting);
                    // An id of the process that ended means nothing to this one.
                    machine.chores.loading = None;
                    let sent = send::<List>(app, name, &Empty {}, Purpose::List);
                    if let Some(machine) = app.machine_mut(name) {
                        machine.companions.asked(sent);
                    }
                    // Home says when the model is missing, without opening anything.
                    load_model(app, name);
                }
                Err(why) => {
                    machine.link = Link::Failed(why);
                    machine.client = None;
                }
            }
        }
        Purpose::List => {
            let listed = outcome.is_ok();
            if let Some(machine) = app.machine_mut(name) {
                take(&mut machine.companions, id, outcome);
            }
            if listed {
                look_for_chores(app, name);
            }
        }
        Purpose::HomeChores => {
            if let Some(machine) = app.machine_mut(name) {
                take(&mut machine.chores, id, outcome);
            }
        }
        Purpose::Overview(c) => {
            let Some(open) = open_on(app, name, c) else {
                return;
            };
            if open.overview.loading != Some(id) {
                return;
            }
            open.stale_vectors = matches!(&outcome, Err(e) if e.code == RpcError::REEMBED);
            let failed = outcome.is_err();
            take(&mut open.overview, id, outcome);
            if let Some(overview) = &open.overview.value {
                open.name = overview.name.clone();
            }
            // Whether it failed for want of the model, or what a rebuild needs.
            if failed {
                load_model(app, name);
            }
        }
        Purpose::ModelState => {
            if let Some(machine) = app.machine_mut(name) {
                take(&mut machine.model, id, outcome);
            }
        }
        Purpose::TidyReport | Purpose::TidyRun(_) | Purpose::Download => {
            tidy::answer(app, name, id, purpose, outcome)
        }
        Purpose::Memories(c) => {
            if let Some(open) = open_on(app, name, c) {
                take(&mut open.memories, id, outcome);
                open.refilter();
            }
        }
        Purpose::Facts(c) => {
            if let Some(open) = open_on(app, name, c) {
                take(&mut open.issues, id, outcome);
                open.refilter();
            }
        }
        Purpose::Detail(c, memory) => {
            if let Some(open) = open_on(app, name, c).filter(|o| o.opened == Some(memory)) {
                take(&mut open.detail, id, outcome);
            }
        }
        Purpose::Recall(c) => {
            if let Some(open) = open_on(app, name, c) {
                take(&mut open.found, id, outcome);
            }
        }
        Purpose::Log(c) => {
            if let Some(open) = open_on(app, name, c) {
                take(&mut open.log, id, outcome);
            }
        }
        Purpose::DeletePlan(c) => {
            if let Some(Open {
                asking: Some(Asking::Delete { plan, .. }),
                ..
            }) = open_on(app, name, c)
            {
                take(plan, id, outcome);
            }
        }
        Purpose::RollbackPlan(c) => {
            if let Some(Open {
                asking: Some(Asking::Rollback { plan, .. }),
                ..
            }) = open_on(app, name, c)
            {
                take(plan, id, outcome);
            }
        }
        Purpose::Snapshots(c) => {
            if let Some(open) = open_on(app, name, c) {
                take(&mut open.snapshots, id, outcome);
            }
        }
        Purpose::RestorePlan(c) => {
            if let Some(Open {
                asking: Some(Asking::Restore { plan, .. }),
                ..
            }) = open_on(app, name, c)
            {
                take(plan, id, outcome);
            }
        }
        Purpose::GatewayRestart => {
            if let Some(g) = app.gateway.as_mut().filter(|g| g.machine == name) {
                take(&mut g.done, id, outcome);
            }
        }
        Purpose::Lint(c) => {
            if let Some(open) = open_on(app, name, c) {
                take(&mut open.lint, id, outcome);
            }
        }
        Purpose::Persona(c) => {
            if let Some(open) = open_on(app, name, c) {
                take(&mut open.persona, id, outcome);
            }
        }
        Purpose::Guide => {
            if let Some(guide) = app.guide.as_mut() {
                take(guide, id, outcome);
            }
        }
        Purpose::EditRead(target) => {
            let read = editor::read_answer(&target, outcome);
            editor::got_read(app, name, &target, read);
        }
        Purpose::EditWrite(target) => editor::got_write(app, name, &target, id, outcome),
        Purpose::LoreList | Purpose::LoreLint | Purpose::LoreEntry(_) | Purpose::LoreChange(_) => {
            lore::answer(app, name, id, purpose, outcome)
        }
        Purpose::Draft => draft::answer(app, name, id, outcome),
        Purpose::Init => draft::created(app, name, id, outcome),
        Purpose::Export | Purpose::Import | Purpose::ExportRemove => {
            transfer::answer(app, name, id, purpose, outcome)
        }
        Purpose::Tics => tics::answer(app, id, outcome),
        Purpose::Eval => tics::checked(app, name, id, outcome),
        Purpose::Move => moving::answer(app, name, id, outcome),
        Purpose::Notes(c) => {
            if let Some(open) = open_on(app, name, c) {
                take(&mut open.notes, id, outcome);
            }
        }
        Purpose::StrikePlan(c) => {
            if let Some(Open {
                asking: Some(Asking::StrikeBy { plan, .. }),
                ..
            }) = open_on(app, name, c)
            {
                take(plan, id, outcome);
            }
        }
        Purpose::Repair(c, kind) => {
            // The gateway's restart is offered only where a gateway runs clanka.
            let hermes = app.machine(name).is_some_and(Machine::hermes);
            let forked = match kind {
                RepairKind::Fork => parse::<Forked>(outcome.clone()).ok(),
                _ => None,
            };
            let Some(open) = open_on(app, name, c) else {
                return;
            };
            if !matches!(open.repair, Repair::Running { id: running, .. } if running == id) {
                return;
            }
            open.repair = repaired(&kind, outcome);
            if let Repair::Done { gateway, .. } = &mut open.repair {
                *gateway &= hermes;
            }
            match (&kind, &open.repair) {
                (RepairKind::Update, repair) => {
                    open.update_failed = matches!(repair, Repair::Failed { .. })
                }
                // Continuing settles the persona, and unfreezing keeps the
                // memories as they are: no update is left to retry.
                (RepairKind::Continue | RepairKind::Unfreeze, Repair::Done { .. }) => {
                    open.update_failed = false
                }
                _ => {}
            }
            if matches!(kind, RepairKind::Forget | RepairKind::StrikeBy) {
                lore::lore_written(app, name);
            }
            if let Some(forked) = forked {
                forked_to(app, name, forked);
                return;
            }
            if let RepairKind::Download { rebuild } = kind {
                load_model(app, name);
                let fetched =
                    open_on(app, name, c).is_some_and(|o| matches!(o.repair, Repair::Done { .. }));
                // Doctor may have been turned off while the model came down:
                // a repair never starts without it.
                if rebuild && fetched && !app.doctor_on() {
                    if let Some(open) = open_on(app, name, c) {
                        open.repair = Repair::Done {
                            summary: "The embedding model is here. Doctor was turned off, so the \
                                      rebuild was not started: turn it on and press Rebuild \
                                      vectors… again."
                                .into(),
                            notes: Vec::new(),
                            gateway: false,
                        };
                    }
                    return;
                }
                if rebuild && fetched {
                    doctor::reembed(app);
                    return;
                }
            }
            let Some(open) = open_on(app, name, c) else {
                return;
            };
            if let (RepairKind::Delete(ids), Repair::Done { .. }) = (&kind, &open.repair) {
                if open.opened.is_some_and(|m| ids.contains(&m)) {
                    open.opened = None;
                }
                open.ticked.clear();
            }
            if matches!(kind, RepairKind::Reread(_) | RepairKind::Rollback(_)) {
                open.ticked.clear();
            }
            // What a repair changed is read again, as Refresh does.
            load_companion(app);
            if matches!(
                kind,
                RepairKind::Snapshot | RepairKind::Restore(_) | RepairKind::RemoveSnapshot(_)
            ) {
                load_snapshots(app);
            }
        }
    }
}

/// A fork went through: the soul.md now starts `forked.id`, which the app
/// opens on its Soul tab, and the machine's list is read again.
fn forked_to(app: &mut App, machine: &str, forked: Forked) {
    let done = app
        .open
        .as_ref()
        .map(|o| (o.name.clone(), o.repair.clone()));
    let Some((name, repair)) = done else {
        return;
    };
    // An edit of the soul.md under the archived ID could only be refused now.
    if app
        .editing
        .as_ref()
        .is_some_and(|e| e.is(machine, &Target::Soul(forked.archived)))
    {
        editor::abandon(app);
    }
    app.doctor
        .retain(|k| !(k.machine == machine && k.companion == forked.archived));
    refresh(app);
    let key = CompanionKey {
        machine: machine.to_owned(),
        companion: forked.id,
    };
    select_companion(app, key, name);
    if let Some(open) = app.open.as_mut() {
        open.repair = repair;
    }
    show_tab(app, Tab::Soul);
}

// REQUESTS

/// Sends a request to a machine that greeted the app.
pub fn send<M: Method>(
    app: &mut App,
    machine: &str,
    params: &M::Params,
    purpose: Purpose,
) -> Result<u64, String> {
    let m = app
        .machine_mut(machine)
        .ok_or_else(|| format!("{machine} is no longer in the list."))?;
    if !matches!(m.link, Link::Connected(_)) {
        return Err(format!("{machine} is not connected."));
    }
    // A client whose stream ended in the drain being answered is still here
    // until its `Closed` is taken in: a request sent to it would never answer.
    let client = m
        .client
        .as_mut()
        .filter(|c| !c.is_closed())
        .ok_or_else(|| format!("{machine} is not connected."))?;
    Ok(client.send::<M>(params, purpose))
}

fn client_of<'a>(app: &'a mut App, machine: &str) -> Option<&'a mut Client<Purpose>> {
    app.machine_mut(machine)?.client.as_mut()
}

/// Asks for something about the open companion, into the `Data` `pick`
/// chooses. A request for it still out is cancelled: the newer one replaces it.
pub(super) fn load<M: Method, T>(
    app: &mut App,
    params: M::Params,
    purpose: Purpose,
    pick: fn(&mut Open) -> &mut Data<T>,
) {
    let Some(open) = app.open.as_mut() else {
        return;
    };
    let machine = open.key.machine.clone();
    let old = pick(open).loading.take();
    if let (Some(old), Some(client)) = (old, client_of(app, &machine)) {
        client.abandon(old);
    }
    let sent = send::<M>(app, &machine, &params, purpose);
    if let Some(open) = app.open.as_mut() {
        pick(open).asked(sent);
    }
}

/// Reads the open companion again: its overview, memories and facts never
/// said, and the memory and log when they are shown.
pub fn load_companion(app: &mut App) {
    let Some(open) = &app.open else {
        return;
    };
    let companion = open.key.companion;
    let (opened, log) = (open.opened, open.log.value.is_some());
    let (soul, notes) = (open.lint.value.is_some(), open.notes.value.is_some());
    let snapshots = open.snapshots.value.is_some();
    let c = Companion { companion };
    load::<GetOverview, _>(app, c.clone(), Purpose::Overview(companion), |o| {
        &mut o.overview
    });
    load::<Memories, _>(app, c.clone(), Purpose::Memories(companion), |o| {
        &mut o.memories
    });
    load::<CheckFacts, _>(app, c, Purpose::Facts(companion), |o| &mut o.issues);
    if let Some(memory) = opened {
        load_detail(app, memory);
    }
    if log || app.tab == Tab::Log {
        load_log(app);
    }
    if soul || app.tab == Tab::Soul {
        load_soul(app);
    }
    if notes || app.tab == Tab::Lore {
        load_notes(app);
    }
    if snapshots || app.tab == Tab::Doctor && app.doctor_on() {
        load_snapshots(app);
    }
}

fn load_detail(app: &mut App, memory: i64) {
    let Some(open) = &app.open else {
        return;
    };
    let companion = open.key.companion;
    load::<GetDetail, _>(
        app,
        MemoryOf { companion, memory },
        Purpose::Detail(companion, memory),
        |o| &mut o.detail,
    );
}

/// The Soul tab's lint and persona, read from the soul.md: no database opens.
pub fn load_soul(app: &mut App) {
    let Some(open) = &app.open else {
        return;
    };
    let companion = open.key.companion;
    let c = Companion { companion };
    load::<SoulLint, _>(app, c.clone(), Purpose::Lint(companion), |o| &mut o.lint);
    load::<SoulPersona, _>(app, c, Purpose::Persona(companion), |o| &mut o.persona);
}

/// The Soul tab's Guide: `clanka soul guide`, read once.
pub fn show_guide(app: &mut App) {
    if app.guide.as_ref().is_some_and(|g| g.value.is_some()) {
        app.guide.as_mut().expect("checked").error = None;
        return;
    }
    let Some(machine) = app.open.as_ref().map(|o| o.key.machine.clone()) else {
        return;
    };
    let sent = send::<SoulGuide>(app, &machine, &Empty {}, Purpose::Guide);
    let mut guide = Data::default();
    guide.asked(sent);
    app.guide = Some(guide);
}

pub fn load_log(app: &mut App) {
    let Some(open) = &app.open else {
        return;
    };
    let companion = open.key.companion;
    let since = open.period.since(text::now_ms());
    load::<Log, _>(
        app,
        Since { companion, since },
        Purpose::Log(companion),
        |o| &mut o.log,
    );
}

/// Reads a machine's list of companions again.
fn list_machine(app: &mut App, name: &str) {
    let old = app
        .machine_mut(name)
        .and_then(|m| m.companions.loading.take());
    if let (Some(old), Some(client)) = (old, client_of(app, name)) {
        client.abandon(old);
    }
    let sent = send::<List>(app, name, &Empty {}, Purpose::List);
    if let Some(m) = app.machine_mut(name) {
        m.companions.asked(sent);
    }
}

/// Reads which embedding model a machine's config.toml names and whether its
/// files are there, unless that is already being read.
fn load_model(app: &mut App, name: &str) {
    if app.machine(name).is_none_or(|m| m.model.loading.is_some()) {
        return;
    }
    let sent = send::<EmbeddingState>(app, name, &Empty {}, Purpose::ModelState);
    if let Some(m) = app.machine_mut(name) {
        m.model.asked(sent);
    }
}

/// Refresh: the list of companions on every connected machine, and the open
/// companion. A machine that failed is connected again.
pub fn refresh(app: &mut App) {
    let names: Vec<(String, bool)> = app
        .machines
        .iter()
        .map(|m| (m.name.clone(), matches!(m.link, Link::Connected(_))))
        .collect();
    for (name, connected) in names {
        if connected {
            // Its answer looks for chores again while Home shows.
            list_machine(app, &name);
            load_model(app, &name);
        } else if app.live
            && app
                .machine(&name)
                .is_some_and(|m| matches!(m.link, Link::Failed(_)))
        {
            connect(app, &name);
        }
    }
    load_companion(app);
    load_lore(app);
    // Tidy opens every companion on the machine: only for the page shown.
    if matches!(app.selected, Some(Selected::Tidy(_))) {
        load_tidy(app);
    }
}

// HOME

/// Asks a connected machine for the tidy report Home lists its chores from: a
/// look, never a run, only while Home shows and Settings' switch is on. A look
/// still out is replaced. Not beside chores or a download at work on that
/// machine's Tidy page: a look beside a run would race it.
fn look_for_chores(app: &mut App, name: &str) {
    let busy = app
        .tidy
        .as_ref()
        .is_some_and(|p| p.machine == name && p.busy());
    if !app.prefs.chores_at_launch || app.selected.is_some() || busy {
        return;
    }
    let old = app.machine_mut(name).and_then(|m| m.chores.loading.take());
    if let (Some(old), Some(client)) = (old, client_of(app, name)) {
        client.abandon(old);
    }
    let order = TidyOrder {
        companion: None,
        apply: false,
        sleep: false,
        strike_repeats: false,
    };
    let sent = send::<Tidy>(app, name, &order, Purpose::HomeChores);
    if let Some(m) = app.machine_mut(name) {
        m.chores.asked(sent);
    }
}

/// Another page is chosen: a look still out is stopped, so it never runs beside
/// the Tidy page's own, and the reports go. Home comes back only when the page
/// shown was on a machine that is removed, and by then they may be stale.
pub(crate) fn leave_home(app: &mut App) {
    let names: Vec<String> = app.machines.iter().map(|m| m.name.clone()).collect();
    for name in names {
        let old = app.machine_mut(&name).and_then(|m| m.chores.loading.take());
        if let (Some(old), Some(client)) = (old, client_of(app, &name)) {
            client.abandon(old);
        }
        if let Some(m) = app.machine_mut(&name) {
            m.chores = Data::default();
        }
    }
}

// CHOOSING

pub fn select_companion(app: &mut App, key: CompanionKey, name: String) {
    app.menu = None;
    leave_home(app);
    app.selected = Some(Selected::Companion(key.clone()));
    if app.open.as_ref().is_some_and(|o| o.key == key) {
        return;
    }
    app.open = Some(Open::new(key, name));
    load_companion(app);
}

pub fn show_tab(app: &mut App, tab: Tab) {
    app.tab = tab;
    app.menu = None;
    if tab == Tab::Log
        && app
            .open
            .as_ref()
            .is_some_and(|o| o.log.value.is_none() && o.log.loading.is_none())
    {
        load_log(app);
    }
    if tab == Tab::Soul
        && app
            .open
            .as_ref()
            .is_some_and(|o| o.lint.value.is_none() && o.lint.loading.is_none())
    {
        load_soul(app);
    }
    if tab == Tab::Doctor
        && app.doctor_on()
        && app
            .open
            .as_ref()
            .is_some_and(|o| o.snapshots.value.is_none() && o.snapshots.loading.is_none())
    {
        load_snapshots(app);
    }
    if tab == Tab::Lore
        && app
            .open
            .as_ref()
            .is_some_and(|o| o.notes.value.is_none() && o.notes.loading.is_none())
    {
        load_notes(app);
    }
}

pub fn set_period(app: &mut App, period: Period) {
    if let Some(open) = app.open.as_mut() {
        open.period = period;
    }
    app.menu = None;
    load_log(app);
}

pub fn open_memory(app: &mut App, memory: i64) {
    let Some(open) = app.open.as_mut() else {
        return;
    };
    if open.opened == Some(memory) {
        return;
    }
    open.opened = Some(memory);
    open.detail = Data::default();
    load_detail(app, memory);
}

pub fn close_memory(app: &mut App) {
    let Some(open) = app.open.as_mut() else {
        return;
    };
    open.opened = None;
    let old = open.detail.loading.take();
    let machine = open.key.machine.clone();
    if let (Some(old), Some(client)) = (old, client_of(app, &machine)) {
        client.abandon(old);
    }
}

/// Runs the query in the Recall field. One still running is cancelled.
pub fn recall(app: &mut App) {
    let Some(open) = app.open.as_mut() else {
        return;
    };
    let query = open.query.text.trim().to_owned();
    if query.is_empty() {
        return;
    }
    open.asked = query.clone();
    let companion = open.key.companion;
    load::<Recall, _>(
        app,
        Query { companion, query },
        Purpose::Recall(companion),
        |o| &mut o.found,
    );
}

// MACHINES

/// Opens Add a machine, over Settings' Machines.
pub fn begin_adding(app: &mut App) {
    let suggestions = if app.live {
        machines::read_ssh_hosts()
    } else {
        Vec::new()
    };
    app.adding = Some(Adding {
        target: rune::TextEdit::new(""),
        suggestions,
        error: None,
    });
}

/// Adds the SSH target typed in the dialog, keeps it and connects to it.
pub fn add_machine(app: &mut App) {
    let Some(adding) = &app.adding else {
        return;
    };
    let target = adding.target.text.trim().to_owned();
    let error = machines::check_target(&target)
        .err()
        .map(str::to_owned)
        .or_else(|| {
            app.machine(&target)
                .map(|_| format!("{target} is already in the list."))
        });
    if let Some(error) = error {
        if let Some(adding) = app.adding.as_mut() {
            adding.error = Some(error);
        }
        return;
    }
    app.adding = None;
    app.machines.push(Machine::new(target.clone(), true));
    save_machines(app);
    if app.live {
        connect(app, &target);
    }
}

/// Removes an SSH target. Dropping its client closes `ssh`.
pub fn remove_machine(app: &mut App, name: &str) {
    if !app.machine(name).is_some_and(|m| m.remote) {
        return;
    }
    app.machines.retain(|m| m.name != name);
    app.doctor.retain(|key| key.machine != name);
    if app.editing.as_ref().is_some_and(|e| e.machine == name) {
        editor::abandon(app);
    }
    if app.open.as_ref().is_some_and(|o| o.key.machine == name) {
        app.open = None;
    }
    if app.lore.as_ref().is_some_and(|p| p.machine == name) {
        app.lore = None;
    }
    if app.tidy.as_ref().is_some_and(|p| p.machine == name) {
        app.tidy = None;
    }
    if app.machine_open.as_deref() == Some(name) {
        app.machine_open = None;
    }
    if app.drafting.as_ref().is_some_and(|d| d.machine == name) {
        app.drafting = None;
    }
    if app.creating.as_ref().is_some_and(|c| c.machine == name) {
        app.creating = None;
    }
    if app
        .exporting
        .as_ref()
        .is_some_and(|e| e.key.machine == name)
    {
        app.exporting = None;
    }
    if app.importing.as_ref().is_some_and(|i| i.machine == name) {
        app.importing = None;
    }
    if app.add_menu.as_deref() == Some(name) {
        app.add_menu = None;
    }
    let gone = match &app.selected {
        Some(Selected::Companion(key)) => key.machine == name,
        Some(Selected::Lore(machine) | Selected::Tidy(machine)) => machine == name,
        // The Toolbox asks This Mac, which is never removed.
        Some(Selected::Toolbox) | None => false,
    };
    if gone {
        app.selected = None;
    }
    save_machines(app);
    if app.prefs.collapsed.remove(name) {
        save_prefs(app);
    }
}

// SETTINGS

/// Opens the Settings window, or brings it forward, on `tab` when given.
pub fn open_settings(app: &mut App, tx: &mut rune::Tx, tab: Option<SettingsTab>) {
    if let Some(tab) = tab {
        app.settings_tab = tab;
    }
    if let Some(window) = &app.settings {
        window.focus();
        return;
    }
    app.settings = Some(tx.open_shared_window(crate::view::settings::window()));
}

/// Settings' Appearance: every window, at once, and kept.
pub fn set_appearance(app: &mut App, appearance: Appearance) {
    app.prefs.appearance = appearance;
    if let Some(handle) = &app.menu_bar {
        handle.set_color_scheme(appearance.scheme());
    }
    save_prefs(app);
}

/// Settings' Theme: every window, at once, and kept.
pub fn set_palette(app: &mut App, palette: Palette) {
    app.prefs.palette = palette;
    app.theme_menu = false;
    save_prefs(app);
}

/// Settings' Size and View's zoom items: both windows at `zoom`, and kept.
pub fn set_zoom(app: &mut App, zoom: f32) {
    app.prefs.zoom = zoom;
    save_prefs(app);
}

/// View's Zoom In and Zoom Out: the next step of `prefs::ZOOMS` up or down, if there is one.
pub fn zoom_by(app: &mut App, steps: isize) {
    let last = crate::prefs::ZOOMS.len() - 1;
    let at = crate::prefs::zoom_step(app.prefs.zoom).saturating_add_signed(steps);
    set_zoom(app, crate::prefs::ZOOMS[at.min(last)]);
}

/// Settings' Editor: the command a soul.md or lore entry opens in, kept as typed.
pub fn set_editor(app: &mut App) {
    let typed = app.editor_field.text.trim().to_owned();
    app.prefs.editor = (!typed.is_empty()).then_some(typed);
    save_prefs(app);
}

/// A machine's name in the sidebar: folds its companions away, or brings them
/// back, and is kept.
pub fn toggle_machine(app: &mut App, name: &str) {
    if !app.prefs.collapsed.remove(name) {
        app.prefs.collapsed.insert(name.to_owned());
    }
    save_prefs(app);
}

pub fn set_check_at_launch(app: &mut App, on: bool) {
    app.prefs.check_at_launch = on;
    save_prefs(app);
}

/// Settings' Look for chores at launch: on while Home shows, every connected
/// machine is looked at now; off, what Home lists goes, and a look still out stops.
pub fn set_chores_at_launch(app: &mut App, on: bool) {
    app.prefs.chores_at_launch = on;
    save_prefs(app);
    if on {
        let connected: Vec<String> = app
            .machines
            .iter()
            .filter(|m| matches!(m.link, Link::Connected(_)))
            .map(|m| m.name.clone())
            .collect();
        for name in connected {
            look_for_chores(app, &name);
        }
    } else {
        leave_home(app);
    }
}

fn save_prefs(app: &App) {
    let (Some(file), true) = (&app.prefs_file, app.live) else {
        return;
    };
    // The setting holds for now; only the next launch would miss it.
    if let Err(why) = crate::prefs::save(file, &app.prefs) {
        eprintln!("clanka-app: {why}");
    }
}

fn save_machines(app: &mut App) {
    let (Some(file), true) = (&app.machines_file, app.live) else {
        return;
    };
    let targets: Vec<String> = app
        .machines
        .iter()
        .filter(|m| m.remote)
        .map(|m| m.name.clone())
        .collect();
    // The list still holds the change; only the next launch would miss it.
    if let Err(why) = machines::save(file, &targets) {
        eprintln!("clanka-app: {why}");
    }
}
