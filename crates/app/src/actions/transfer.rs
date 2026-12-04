//! Moving a companion between machines by hand: Export… writes it to a new
//! directory on its machine, Import… sets one up from such a directory, and
//! Delete the export… takes away what an export wrote once the import opened.
//! A directory is absolute or under `~/`, checked before anything is sent.

use super::{client_of, list_machine, parse, select_companion, send};
use crate::machines::{THIS_MAC, shell_quote};
use crate::state::{App, CompanionKey, Exporting, Importing, Purpose, Removal, Repair, directory};
use clanka_protocol::model::{ExportRemoved, Exported, Imported};
use clanka_protocol::{Directory, Export, ExportRemove, ExportTo, Import, RpcError};
use rune::TextEdit;
use serde_json::Value;
use std::path::Path;

/// A directory name made from a companion's: lowercase words joined by `-`.
fn slug(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        "companion".into()
    } else {
        words.join("-")
    }
}

// EXPORT

/// Export… in the toolbar: the open companion, opened or not.
pub fn begin_export(app: &mut App) {
    let Some(open) = &app.open else {
        return;
    };
    if app.exporting.as_ref().is_some_and(|e| e.running.is_some()) {
        return;
    }
    let dir = format!("~/{}-export", slug(&open.name));
    app.exporting = Some(Exporting {
        key: open.key.clone(),
        name: open.name.clone(),
        dir: TextEdit::new(dir),
        running: None,
        error: None,
    });
}

/// Choose…'s answer on This Mac: the export goes in a new directory there.
pub fn export_into(app: &mut App, parent: &Path) {
    if let Some(e) = app.exporting.as_mut().filter(|e| e.running.is_none()) {
        let dir = parent.join(format!("{}-export", slug(&e.name)));
        e.dir = TextEdit::new(dir.to_string_lossy());
        e.error = None;
    }
}

/// Export: refused here when the directory is not a whole path.
pub fn export(app: &mut App) {
    let Some(e) = app.exporting.as_ref().filter(|e| e.running.is_none()) else {
        return;
    };
    let dir = match directory(&e.dir.text) {
        Ok(dir) => dir,
        Err(why) => {
            if let Some(e) = app.exporting.as_mut() {
                e.error = Some(why);
            }
            return;
        }
    };
    let (machine, companion) = (e.key.machine.clone(), e.key.companion);
    let sent = send::<Export>(app, &machine, &ExportTo { companion, dir }, Purpose::Export);
    if let Some(e) = app.exporting.as_mut() {
        match sent {
            Ok(id) => {
                e.running = Some(id);
                e.error = None;
            }
            Err(why) => e.error = Some(why),
        }
    }
}

/// Closes the dialog. An export cannot be stopped once it started.
pub fn close_export(app: &mut App) {
    if app.exporting.as_ref().is_some_and(|e| e.running.is_none()) {
        app.exporting = None;
    }
}

/// What Export says when it is done: where it is, the lore it left out, and
/// how to copy it to each other machine in the sidebar.
pub fn exported_status(app: &App, machine: &str, e: &Exported) -> Repair {
    let mut notes = Vec::new();
    if !e.lore.is_empty() {
        notes.push(format!(
            "The lore it is granted is not in the export: {}. Copy those entries from {} too.",
            e.lore.join(", "),
            e.lore_dir
        ));
    }
    let dir = shell_quote(&e.dir);
    for other in app.machines.iter().filter(|m| m.name != machine) {
        let to = &other.name;
        let line = match (machine == THIS_MAC, to == THIS_MAC) {
            (true, _) => format!("scp -r {dir} {to}:"),
            (false, true) => format!("scp -r {machine}:{dir} ~/"),
            (false, false) => format!("scp -3 -r {machine}:{dir} {to}:"),
        };
        notes.push(format!("To {to}: `{line}`, then Import… there."));
    }
    Repair::Done {
        summary: format!(
            "Exported {} to {}. It holds the database key in plain text beside the database: \
             keep it where only you can read it, and delete it once it is imported.",
            e.name, e.dir
        ),
        notes,
    }
}

// IMPORT

/// + › Import…: the dialog for that machine.
pub fn begin_import(app: &mut App, machine: String) {
    app.add_menu = None;
    if app.importing.as_ref().is_some_and(|i| i.running.is_some()) {
        return;
    }
    let remote = app.machine(&machine).is_some_and(|m| m.remote);
    app.importing = Some(Importing::new(machine, if remote { "~/" } else { "" }));
}

/// Choose…'s answer on This Mac: the export directory.
pub fn import_from(app: &mut App, dir: &Path) {
    if let Some(i) = app.importing.as_mut().filter(|i| i.running.is_none()) {
        i.dir = TextEdit::new(dir.to_string_lossy());
        i.error = None;
    }
}

pub fn import(app: &mut App) {
    let Some(i) = app
        .importing
        .as_ref()
        .filter(|i| i.running.is_none() && i.imported.is_none())
    else {
        return;
    };
    let dir = match directory(&i.dir.text) {
        Ok(dir) => dir,
        Err(why) => {
            if let Some(i) = app.importing.as_mut() {
                i.error = Some(why);
            }
            return;
        }
    };
    let machine = i.machine.clone();
    let sent = send::<Import>(
        app,
        &machine,
        &Directory { dir: dir.clone() },
        Purpose::Import,
    );
    if let Some(i) = app.importing.as_mut() {
        match sent {
            Ok(id) => {
                i.running = Some(id);
                i.from = dir;
                i.error = None;
            }
            Err(why) => i.error = Some(why),
        }
    }
}

/// Cancel: stops an import before its key is stored, which leaves nothing;
/// else closes the dialog.
pub fn cancel_import(app: &mut App) {
    let Some(i) = app.importing.as_ref() else {
        return;
    };
    let running = i.running.or(match i.removal {
        Removal::Running(id) => Some(id),
        _ => None,
    });
    match running {
        Some(id) => {
            let machine = i.machine.clone();
            if let Some(client) = client_of(app, &machine) {
                client.cancel(id);
            }
        }
        None => app.importing = None,
    }
}

/// Open: the imported companion, and the dialog closes.
pub fn open_imported(app: &mut App) {
    let Some((machine, imported)) = app
        .importing
        .as_ref()
        .and_then(|i| Some((i.machine.clone(), i.imported.clone()?)))
    else {
        return;
    };
    app.importing = None;
    let key = CompanionKey {
        machine,
        companion: imported.id,
    };
    select_companion(app, key, imported.name);
}

/// Delete the export…: asks first, only after an import that opened.
pub fn ask_remove(app: &mut App, asking: bool) {
    if let Some(i) = app.importing.as_mut().filter(|i| {
        i.imported
            .as_ref()
            .is_some_and(|m| m.check == clanka_protocol::model::Check::Opened)
    }) && matches!(
        i.removal,
        Removal::None | Removal::Asking | Removal::Failed(_)
    ) {
        i.removal = if asking {
            Removal::Asking
        } else {
            Removal::None
        };
    }
}

/// The yes: `export.remove` on the directory imported from.
pub fn remove_export(app: &mut App) {
    let Some(i) = app
        .importing
        .as_ref()
        .filter(|i| i.removal == Removal::Asking)
    else {
        return;
    };
    let (machine, dir) = (i.machine.clone(), i.from.clone());
    let sent = send::<ExportRemove>(app, &machine, &Directory { dir }, Purpose::ExportRemove);
    if let Some(i) = app.importing.as_mut() {
        i.removal = match sent {
            Ok(id) => Removal::Running(id),
            Err(why) => Removal::Failed(why),
        };
    }
}

/// An answer to Export, Import or Delete the export.
pub(super) fn answer(
    app: &mut App,
    machine: &str,
    id: u64,
    purpose: Purpose,
    outcome: Result<Value, RpcError>,
) {
    match purpose {
        Purpose::Export => {
            let Some(e) = app
                .exporting
                .as_mut()
                .filter(|e| e.key.machine == machine && e.running == Some(id))
            else {
                return;
            };
            e.running = None;
            let key = e.key.clone();
            match parse::<Exported>(outcome) {
                Ok(done) => {
                    app.exporting = None;
                    let status = exported_status(app, machine, &done);
                    if let Some(open) = app.open.as_mut().filter(|o| o.key == key) {
                        open.repair = status;
                    }
                }
                Err(why) => e.error = Some(why),
            }
        }
        Purpose::Import => {
            let Some(i) = app
                .importing
                .as_mut()
                .filter(|i| i.machine == machine && i.running == Some(id))
            else {
                return;
            };
            i.running = None;
            match parse::<Imported>(outcome) {
                Ok(done) => {
                    i.imported = Some(done);
                    list_machine(app, machine);
                }
                Err(why) => i.error = Some(why),
            }
        }
        Purpose::ExportRemove => {
            let Some(i) = app
                .importing
                .as_mut()
                .filter(|i| i.machine == machine && i.removal == Removal::Running(id))
            else {
                return;
            };
            i.removal = match parse::<ExportRemoved>(outcome) {
                Ok(done) => Removal::Done(done),
                Err(why) => Removal::Failed(why),
            };
        }
        _ => {}
    }
}
