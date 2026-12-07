//! Move…: a companion copied to another machine in one action. The steps
//! run in order: the embedding model downloaded there when it is missing,
//! the companion frozen where it is, exported, copied with `scp` from this
//! Mac, imported there, and both export directories deleted once it opened.
//! The companion stays where it was, frozen: unfreezing it undoes the move.
//! A failure before the import opened it unfreezes it again if Move froze it,
//! and names what is left where.

use super::{client_of, list_machine, load_companion, parse, select_companion, send};
use crate::machines::THIS_MAC;
use crate::state::{App, CompanionKey, MoveStep, Moving, Purpose};
use clanka_protocol::model::{Check, ExportRemoved, Exported, Imported, ModelFetched};
use clanka_protocol::{
    Companion, Directory, EmbeddingDownload, Empty, Export, ExportRemove, ExportTo, Freeze, Import,
    RemoveExport, RpcError, Unfreeze,
};
use serde_json::Value;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// How Move copies: the `scp` arguments, the login shell's PATH, and a flag
/// that asks it to stop.
pub type CopyFn = fn(&[String], Option<&str>, &AtomicBool) -> Result<(), String>;

/// The copy at work, and the flag that stops it.
pub struct Copying {
    run: JoinHandle<Result<(), String>>,
    stop: Arc<AtomicBool>,
}

/// The `scp` arguments that copy `dir` on `from` into the home directory on
/// `to`, through this Mac between two other machines. `~/` stands for this
/// Mac's home, as the line `exported_status` prints says it.
pub fn scp_args(from: &str, dir: &str, to: &str) -> Vec<String> {
    match (from == THIS_MAC, to == THIS_MAC) {
        (true, _) => vec!["-r".into(), dir.into(), format!("{to}:")],
        (false, true) => vec!["-r".into(), format!("{from}:{dir}"), "~/".into()],
        (false, false) => vec![
            "-3".into(),
            "-r".into(),
            format!("{from}:{dir}"),
            format!("{to}:"),
        ],
    }
}

/// Runs `scp` without asking for anything, as the app's `ssh` does, until it
/// ends or `stop` is set, which kills it. `path`, the login shell's PATH,
/// finds the `scp` a terminal runs, and that `scp` its own `ssh`.
pub fn scp(args: &[String], path: Option<&str>, stop: &AtomicBool) -> Result<(), String> {
    let mut command = Command::new("scp");
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let mut child = command
        .args(["-o", "BatchMode=yes"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not run scp: {e}"))?;
    let stderr = child.stderr.take();
    let said = std::thread::spawn(move || {
        stderr
            .map(|e| std::io::read_to_string(e).unwrap_or_default())
            .unwrap_or_default()
    });
    loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("scp: {e}"))? {
            let said = said.join().unwrap_or_default();
            if status.success() {
                return Ok(());
            }
            let last: Vec<&str> = said.lines().rev().take(4).collect();
            let last: Vec<&str> = last.into_iter().rev().collect();
            return Err(format!("scp failed ({status}): {}", last.join(" ")));
        }
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled during the copy.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether Move can start, from what the app knows of both machines.
#[derive(Debug, Clone, PartialEq)]
pub enum MovePlan {
    /// Something it needs is still being read.
    Waiting(String),
    /// It cannot, and nothing is sent.
    Refused(String),
    Ready(Vec<MoveStep>),
}

/// The other connected machines the open companion could move to.
pub fn move_targets(app: &App, from: &str) -> Vec<String> {
    app.machines
        .iter()
        .filter(|m| m.name != from && matches!(m.link, crate::state::Link::Connected(_)))
        .map(|m| m.name.clone())
        .collect()
}

/// The steps Move would take, or why it cannot, while Export… has a machine picked.
pub fn move_plan(app: &App) -> Option<MovePlan> {
    let e = app.exporting.as_ref()?;
    let to = e.to.as_deref()?;
    let Some(there) = app
        .machine(to)
        .filter(|m| matches!(m.link, crate::state::Link::Connected(_)))
    else {
        return Some(MovePlan::Refused(format!("{to} is not connected.")));
    };
    let Some(listed) = &there.companions.value else {
        return Some(match &there.companions.error {
            Some(why) => MovePlan::Refused(format!("What {to} has could not be read: {why}")),
            None => MovePlan::Waiting(format!("Reading what {to} has…")),
        });
    };
    if listed.iter().any(|l| l.id == Some(e.key.companion)) {
        return Some(MovePlan::Refused(format!(
            "{to} already has {}: an import never writes over a companion. Nothing was sent.",
            e.name
        )));
    }
    let opened = app.ever_opened(&e.key);
    let overview = app
        .open
        .as_ref()
        .filter(|o| o.key == e.key)
        .and_then(|o| o.overview.value.as_ref());
    if opened && overview.is_none() {
        return Some(MovePlan::Refused(format!(
            "{} does not open on {}: settle what its page says first, or export it to a \
             directory and import it by hand.",
            e.name, e.key.machine
        )));
    }
    let Some(downloads) = there.rebuild_downloads() else {
        return Some(MovePlan::Waiting(format!(
            "Reading whether {to} has the embedding model…"
        )));
    };
    let mut steps = Vec::new();
    if downloads {
        steps.push(MoveStep::Download);
    }
    let freeze = overview.is_some_and(|o| !o.frozen);
    if freeze {
        steps.push(MoveStep::Freeze);
    }
    steps.extend([MoveStep::Export, MoveStep::Copy, MoveStep::Import]);
    // The freeze is in the database, so the copy arrives frozen.
    if freeze {
        steps.push(MoveStep::Unfreeze);
    }
    steps.push(MoveStep::Remove);
    Some(MovePlan::Ready(steps))
}

/// The Export dialog's picker: a directory on its own machine (`None`), or
/// another machine to move to, whose list and model are read again.
pub fn export_to(app: &mut App, to: Option<String>) {
    app.menu = None;
    let Some(e) = app.exporting.as_mut().filter(|e| e.running.is_none()) else {
        return;
    };
    e.to = to.clone();
    e.error = None;
    if let Some(to) = to {
        list_machine(app, &to);
        super::load_model(app, &to);
    }
}

/// Move: refused unless the plan is ready; else the dialog becomes Move's.
pub fn start_move(app: &mut App) {
    let Some(MovePlan::Ready(steps)) = move_plan(app) else {
        return;
    };
    let frozen_before = app
        .open
        .as_ref()
        .and_then(|o| o.overview.value.as_ref())
        .is_some_and(|o| o.frozen);
    let Some(e) = app.exporting.take() else {
        return;
    };
    app.moving = Some(Moving {
        key: e.key,
        name: e.name,
        to: e.to.unwrap_or_default(),
        steps,
        at: 0,
        running: None,
        copying: None,
        cancelled: false,
        froze: false,
        frozen_before,
        from_dir: None,
        to_dir: None,
        imported: None,
        removed: Vec::new(),
        failed: None,
        unfreezing: None,
        unfroze: None,
        thawed: None,
        asking_leftovers: false,
        deleting: Vec::new(),
    });
    run_step(app);
}

/// A new directory name in the home directory of the machine moved from.
fn move_dir(name: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let stamp: String = crate::text::utc(now)
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    format!("~/{}-move-{stamp}", super::transfer::slug(name))
}

/// Starts the step at `at`, or ends the move when every one ran.
fn run_step(app: &mut App) {
    let Some(m) = app.moving.as_ref() else {
        return;
    };
    let (from, to, companion) = (m.key.machine.clone(), m.to.clone(), m.key.companion);
    let sent = match m.step() {
        None => {
            finished(app);
            return;
        }
        Some(MoveStep::Download) => send::<EmbeddingDownload>(app, &to, &Empty {}, Purpose::Move),
        Some(MoveStep::Freeze) => {
            send::<Freeze>(app, &from, &Companion { companion }, Purpose::Move)
        }
        Some(MoveStep::Export) => {
            let dir = move_dir(&m.name);
            send::<Export>(app, &from, &ExportTo { companion, dir }, Purpose::Move)
        }
        Some(MoveStep::Copy) => {
            let args = scp_args(&from, m.from_dir.as_deref().unwrap_or_default(), &to);
            // `~/` is this Mac's home, which scp would take as a directory named `~`.
            let home = std::env::var("HOME").ok().filter(|h| !h.is_empty());
            if args.iter().any(|a| a == "~/") && home.is_none() {
                fail(
                    app,
                    "HOME is not set, so this Mac's home directory, where the copy goes, is \
                     not known."
                        .into(),
                );
                return;
            }
            let args: Vec<String> = args
                .into_iter()
                .map(|a| match (a.as_str(), &home) {
                    ("~/", Some(home)) => format!("{}/", home.trim_end_matches('/')),
                    _ => a,
                })
                .collect();
            let stop = Arc::new(AtomicBool::new(false));
            let (copy, flag, path) = (app.copy, stop.clone(), app.shell_path());
            let run = crate::update::spawn(app, move || copy(&args, path.as_deref(), &flag));
            if let Some(m) = app.moving.as_mut() {
                m.copying = Some(Copying { run, stop });
            }
            return;
        }
        Some(MoveStep::Import) => {
            let dir = m.to_dir.clone().unwrap_or_default();
            send::<Import>(app, &to, &Directory { dir }, Purpose::Move)
        }
        // A copy with vectors from another model cannot be unfrozen until it
        // is rebuilt there: the outcome says so instead.
        Some(MoveStep::Unfreeze)
            if !m
                .imported
                .as_ref()
                .is_some_and(|i| i.check == Check::Opened) =>
        {
            next(app);
            return;
        }
        Some(MoveStep::Unfreeze) => {
            send::<Unfreeze>(app, &to, &Companion { companion }, Purpose::Move)
        }
        Some(MoveStep::Remove) => {
            let (machine, dir) = if m.removed.is_empty() {
                (to, m.to_dir.clone())
            } else {
                (from, m.from_dir.clone())
            };
            let dir = dir.unwrap_or_default();
            // Not kept as a snapshot: the companion it moved stays whole, and a
            // kept copy would push out an older snapshot.
            let keep = false;
            send::<ExportRemove>(app, &machine, &RemoveExport { dir, keep }, Purpose::Move)
        }
    };
    match sent {
        Ok(id) => {
            if let Some(m) = app.moving.as_mut() {
                m.running = Some(id);
            }
        }
        Err(why) => unsent(app, why),
    }
}

/// A step that could not be sent. Before the import it stops the move. Once
/// the import stored the key, it is that step's result, as a refusal would
/// be, and the move goes on to its end: unfreezing the source beside a copy
/// that opened would let the two drift.
fn unsent(app: &mut App, why: String) {
    let Some(m) = app.moving.as_mut().filter(|m| m.imported.is_some()) else {
        fail(app, why);
        return;
    };
    match m.step() {
        Some(MoveStep::Unfreeze) => {
            m.thawed = Some(Err(why));
            next(app);
        }
        Some(MoveStep::Remove) => {
            let machine = m.step_machine().to_owned();
            removed(app, machine, Err(why));
        }
        _ => fail(app, why),
    }
}

/// Records one export's removal, then removes the other or ends the move.
fn removed(app: &mut App, machine: String, removed: Result<ExportRemoved, String>) {
    let Some(m) = app.moving.as_mut() else {
        return;
    };
    m.removed.push((machine, removed));
    if m.removed.len() < 2 {
        run_step(app);
    } else {
        next(app);
    }
}

fn next(app: &mut App) {
    if let Some(m) = app.moving.as_mut() {
        m.at += 1;
    }
    run_step(app);
}

/// Every step ran, or the import did not open it and the exports stay: both
/// machines are read again, and the companion moved from, frozen now.
fn finished(app: &mut App) {
    let Some(m) = app.moving.as_mut() else {
        return;
    };
    m.at = m.steps.len();
    m.running = None;
    let (from, to, key) = (m.key.machine.clone(), m.to.clone(), m.key.clone());
    list_machine(app, &to);
    list_machine(app, &from);
    if app.open.as_ref().is_some_and(|o| o.key == key) {
        load_companion(app);
    }
}

/// Stops at the step at work: unfreezes what Move froze while nothing was
/// imported, and says what is left.
fn fail(app: &mut App, why: String) {
    let Some(m) = app.moving.as_mut() else {
        return;
    };
    m.running = None;
    m.copying = None;
    m.failed = Some(why);
    if !m.froze || m.imported.is_some() {
        return;
    }
    let (from, companion) = (m.key.machine.clone(), m.key.companion);
    let sent = send::<Unfreeze>(app, &from, &Companion { companion }, Purpose::Move);
    if let Some(m) = app.moving.as_mut() {
        match sent {
            Ok(id) => m.unfreezing = Some(id),
            Err(why) => m.unfroze = Some(Err(why)),
        }
    }
}

/// Cancel: until the import stores the key. A request at work is asked to
/// stop and the copy is killed; the move stops once the step answers.
pub fn cancel_move(app: &mut App) {
    let Some(m) = app.moving.as_mut().filter(|m| m.cancellable()) else {
        return;
    };
    m.cancelled = true;
    if let Some(c) = &m.copying {
        c.stop.store(true, Ordering::Relaxed);
    }
    let machine = m.step_machine().to_owned();
    if let (Some(id), Some(client)) = (m.running, client_of(app, &machine)) {
        client.cancel(id);
    }
}

/// Closes the dialog once the move is over.
pub fn close_move(app: &mut App) {
    if app.moving.as_ref().is_some_and(Moving::over) {
        app.moving = None;
    }
}

/// Open: the companion on the machine it moved to.
pub fn open_moved(app: &mut App) {
    let Some((key, name)) = app.moving.as_ref().filter(|m| m.over()).and_then(|m| {
        let i = m.imported.as_ref()?;
        Some((
            CompanionKey {
                machine: m.to.clone(),
                companion: i.id,
            },
            i.name.clone(),
        ))
    }) else {
        return;
    };
    app.moving = None;
    select_companion(app, key, name);
}

/// Delete what it left…: asks first, once the move is over and an export
/// directory is left.
pub fn ask_leftovers(app: &mut App, asking: bool) {
    if let Some(m) = app.moving.as_mut().filter(|m| m.offers_cleanup()) {
        m.asking_leftovers = asking;
    }
}

/// The yes: `export.remove` on each directory left, without keeping its
/// database, since the companion it was copied from is whole.
pub fn delete_leftovers(app: &mut App) {
    let Some(m) = app
        .moving
        .as_mut()
        .filter(|m| m.asking_leftovers && m.offers_cleanup())
    else {
        return;
    };
    m.asking_leftovers = false;
    for (machine, dir) in m.left() {
        let keep = false;
        let sent = send::<ExportRemove>(app, &machine, &RemoveExport { dir, keep }, Purpose::Move);
        if let Some(m) = app.moving.as_mut() {
            match sent {
                Ok(id) => m.deleting.push((machine, id)),
                Err(why) => m.removed.push((machine, Err(why))),
            }
        }
    }
}

/// Takes in a finished copy. True when the dialog changed.
pub fn poll_move(app: &mut App) -> bool {
    let finished = app
        .moving
        .as_ref()
        .and_then(|m| m.copying.as_ref())
        .is_some_and(|c| c.run.is_finished());
    if !finished {
        return false;
    }
    let Some(copying) = app.moving.as_mut().and_then(|m| m.copying.take()) else {
        return false;
    };
    let copied = copying
        .run
        .join()
        .unwrap_or_else(|_| Err("The copy stopped unexpectedly.".into()));
    let cancelled = app.moving.as_ref().is_some_and(|m| m.cancelled);
    match copied {
        Ok(()) if !cancelled => next(app),
        Ok(()) => fail(app, "Cancelled.".into()),
        Err(why) => fail(app, why),
    }
    true
}

/// An answer to a step of Move, or to the unfreeze after a failure.
pub(super) fn answer(app: &mut App, machine: &str, id: u64, outcome: Result<Value, RpcError>) {
    let Some(m) = app.moving.as_mut() else {
        return;
    };
    if m.unfreezing == Some(id) && machine == m.key.machine {
        m.unfreezing = None;
        m.unfroze = Some(parse::<clanka_protocol::model::Frozen>(outcome).map(drop));
        let key = m.key.clone();
        if app.open.as_ref().is_some_and(|o| o.key == key) {
            load_companion(app);
        }
        return;
    }
    if let Some(at) = m
        .deleting
        .iter()
        .position(|(mm, pending)| mm == machine && *pending == id)
    {
        m.deleting.remove(at);
        let removed = parse::<ExportRemoved>(outcome);
        m.removed.push((machine.to_owned(), removed));
        return;
    }
    if m.running != Some(id) || m.step_machine() != machine {
        return;
    }
    m.running = None;
    let Some(step) = m.step() else {
        return;
    };
    // A step that went through is recorded before a Stop is heeded, so the
    // failure unfreezes what it froze and names what it wrote. An import that
    // went through stored the key and cannot be taken back: it goes on.
    let cancelled = m.cancelled;
    let go_on = move |app: &mut App| {
        if cancelled {
            fail(app, "Cancelled.".into());
        } else {
            next(app);
        }
    };
    match step {
        MoveStep::Download => match parse::<ModelFetched>(outcome) {
            Ok(_) => {
                super::load_model(app, machine);
                go_on(app);
            }
            Err(why) => fail(
                app,
                format!("The embedding model was not downloaded: {why}"),
            ),
        },
        MoveStep::Freeze => match parse::<clanka_protocol::model::Frozen>(outcome) {
            Ok(_) => {
                if let Some(m) = app.moving.as_mut() {
                    m.froze = true;
                }
                go_on(app);
            }
            Err(why) => fail(app, format!("It was not frozen: {why}")),
        },
        MoveStep::Export => match parse::<Exported>(outcome) {
            Ok(done) => {
                if let Some(m) = app.moving.as_mut() {
                    let base = done.dir.rsplit('/').next().unwrap_or_default();
                    m.to_dir = Some(format!("~/{base}"));
                    m.from_dir = Some(done.dir);
                }
                go_on(app);
            }
            Err(why) => fail(app, format!("It was not exported: {why}")),
        },
        MoveStep::Copy => {}
        MoveStep::Import => match parse::<Imported>(outcome) {
            Ok(done) => {
                let opened = matches!(done.check, Check::Opened | Check::Reembed { .. });
                if let Some(m) = app.moving.as_mut() {
                    m.imported = Some(done);
                }
                if opened {
                    next(app);
                } else {
                    finished(app);
                }
            }
            Err(why) => fail(app, format!("It was not imported: {why}")),
        },
        // Whether or not it went, the exports are deleted: the copy is whole,
        // and the outcome says it is still frozen there.
        MoveStep::Unfreeze => {
            let thawed = parse::<clanka_protocol::model::Frozen>(outcome).map(drop);
            if let Some(m) = app.moving.as_mut() {
                m.thawed = Some(thawed);
            }
            next(app);
        }
        MoveStep::Remove => removed(app, machine.to_owned(), parse::<ExportRemoved>(outcome)),
    }
}
