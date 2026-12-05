//! Making and moving companions: the + menu on a machine, New companion,
//! Export…, and Import… with Delete the export….

use super::parts::{meta, para, said};
use crate::actions;
use crate::actions::MovePlan;
use crate::machines::THIS_MAC;
use crate::state::{App, MoveStep, Removal};
use clanka_protocol::model::Check;
use jfalava_ui_rune::{Callout, Tone};
use rune::{El, FileDialogOptions, FileDialogResult, Tx, col, icon, row};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, IconButton, IconButtonVariant, Kit, Menu, MenuItem,
    Progress as Bar, Select, Spinner, TextArea, TextInput, glyphs,
};

/// The + on a machine that answers: New companion…, Draft with the model…, Import….
pub fn add_menu(s: &App, k: &Kit, machine: &str, layer: &mut Vec<El>) -> El {
    let name = machine.to_owned();
    let trigger = IconButton::new(&glyphs::PLUS)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .label(format!("Add a companion on {machine}"))
        .on_press(move |s: &mut App| {
            s.add_menu = if s.add_menu.as_deref() == Some(name.as_str()) {
                None
            } else {
                Some(name.clone())
            }
        })
        .build(k)
        .key(format!("add/{machine}"));
    let (new, draft, import) = (machine.to_owned(), machine.to_owned(), machine.to_owned());
    Menu::new(format!("add-menu/{machine}"))
        .label(format!("Add a companion on {machine}"))
        .trigger(trigger)
        .open(s.add_menu.as_deref() == Some(machine))
        .on_close(|s: &mut App| s.add_menu = None)
        .item(
            MenuItem::new("New companion…")
                .key("add-new")
                .description("From the template's persona, or your own")
                .on_select(move |s: &mut App| actions::begin_new(s, new.clone())),
        )
        .item(
            MenuItem::new("Draft with the model…")
                .key("add-draft")
                .description("The machine's model writes the persona from a brief")
                .on_select(move |s: &mut App| actions::begin_draft(s, draft.clone())),
        )
        .item(
            MenuItem::new("Import…")
                .key("add-import")
                .description("From an export directory on the machine")
                .on_select(move |s: &mut App| actions::begin_import(s, import.clone())),
        )
        .build(k, layer)
}

/// A dialog's row of buttons, at its right.
fn buttons(children: Vec<El>) -> El {
    row().w_full().gap(8.0).justify_end().children(children)
}

fn error(k: &Kit, key: &str, text: String) -> El {
    Callout::new(Tone::Danger)
        .child(said(k, Tone::Danger, text))
        .build(k)
        .key(key.to_owned())
}

/// What a request at work last said, with a bar when it says how far.
fn working(s: &App, k: &Kit, machine: &str, id: u64, otherwise: &str) -> El {
    let progress = s
        .machine(machine)
        .and_then(|m| m.client.as_ref())
        .and_then(|c| {
            c.all_pending()
                .find(|(pending, _)| *pending == id)
                .and_then(|(_, p)| p.progress.clone())
        });
    let body = match progress {
        Some(p) if p.done.is_some() && p.total.is_some_and(|t| t > 0) => {
            let share = p.done.unwrap_or(0) as f32 / p.total.unwrap_or(1) as f32;
            Bar::new(Some(share.min(1.0)))
                .label(p.message)
                .show_value()
                .build(k)
        }
        p => row()
            .gap(8.0)
            .center_y()
            .child(Spinner::new().size(12.0).build(k))
            .child(meta(
                k,
                p.map_or_else(|| otherwise.to_owned(), |p| p.message),
            )),
    };
    Callout::new(Tone::Neutral)
        .build(k)
        .key("working")
        .child(body)
}

/// A folder dialog's answer: the folder, or what went wrong saying why.
fn chosen(
    result: FileDialogResult,
    into: impl FnOnce(&std::path::Path),
    failed: impl FnOnce(String),
) {
    match result {
        Ok(Some(path)) => into(&path),
        Ok(None) => {}
        Err(e) => failed(format!("The folder dialog did not open: {e}")),
    }
}

// NEW COMPANION

pub fn new_companion(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(c) = &s.creating else {
        return;
    };
    let running = c.running.is_some();
    let name = TextInput::new(&c.name)
        .label("Name")
        .placeholder("Mara")
        .width(None)
        .on_edit(|s: &mut App| match s.creating.as_mut() {
            Some(c) => &mut c.name,
            None => &mut s.scratch,
        })
        .build(k)
        .key("new-name");
    let choice = |title: &str, own: bool, key: &str| {
        Button::new(title)
            .variant(if c.own == own {
                ButtonVariant::Contrast
            } else {
                ButtonVariant::Outline
            })
            .disabled(running)
            .on_press(move |s: &mut App| actions::set_own(s, own))
            .build(k)
            .key(key.to_owned())
    };
    let mut persona = col().w_full().gap(6.0).child(para(k, "Persona")).child(
        row()
            .gap(6.0)
            .center_y()
            .child(choice("The template", false, "persona-template"))
            .child(choice("My own", true, "persona-own")),
    );
    if c.own {
        persona = persona
            .child(
                TextArea::new(&c.body)
                    .label("Persona")
                    .placeholder("# Mara\n\nWho she is, how she talks, what she values…")
                    .width(None)
                    .rows(8)
                    .on_edit(|s: &mut App| match s.creating.as_mut() {
                        Some(c) => &mut c.body,
                        None => &mut s.scratch,
                    })
                    .build(k)
                    .key("new-body"),
            )
            .child(
                row().w_full().gap(8.0).center_y().child(
                    Button::new("Read from a file…")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .disabled(running)
                        .on_press_tx(|_: &mut App, tx: &mut Tx| {
                            let options = FileDialogOptions {
                                title: "A persona".into(),
                                ..FileDialogOptions::new()
                            }
                            .filter("Markdown", &["md", "txt"]);
                            tx.open_file(options, |s: &mut App, result, _| match result {
                                Ok(Some(path)) => actions::read_body(s, &path),
                                Ok(None) => {}
                                Err(e) => {
                                    if let Some(c) = s.creating.as_mut() {
                                        c.error =
                                            Some(format!("The file dialog did not open: {e}"));
                                    }
                                }
                            });
                        })
                        .build(k)
                        .key("new-from-file"),
                ),
            )
            .child(meta(
                k,
                "From the `# Name` heading on, as a soul.md's persona is written. A file is \
                 read on this Mac and sent as text.",
            ));
    } else {
        persona = persona.child(meta(
            k,
            "A plain persona to fill in on its Soul tab, as every new companion starts.",
        ));
    }
    let mut body = col()
        .w_full()
        .padding(16.0)
        .pt(0.0)
        .gap(12.0)
        .child(col().w_full().gap(6.0).child(para(k, "Name")).child(name))
        .child(persona);
    if let Some(id) = c.running {
        body = body.child(working(s, k, &c.machine, id, "Making it…"));
    }
    if let Some(why) = &c.error {
        body = body.child(error(
            k,
            "new-error",
            format!("No companion was made: {why}"),
        ));
    }
    body = body.child(buttons(vec![
        Button::new(if running { "Stop" } else { "Cancel" })
            .variant(ButtonVariant::Ghost)
            .on_press(actions::cancel_create)
            .build(k)
            .key("cancel-new"),
        Button::new("Create")
            .variant(ButtonVariant::Contrast)
            .disabled(!c.ready())
            .on_press(actions::create)
            .build(k)
            .key("create"),
    ]));
    Dialog::new("creating", format!("New companion on {}", c.machine))
        .description(
            "A soul.md and a key for its memory. The embedding model is downloaded first when it \
             is not on the machine, and nothing is made until it is.",
        )
        .width(560.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(|s: &mut App| {
            if s.creating.as_ref().is_some_and(|c| c.running.is_none()) {
                s.creating = None;
            }
        })
        .child(body)
        .build(k, layer);
}

// EXPORT

pub fn export(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(e) = &s.exporting else {
        return;
    };
    let targets = actions::move_targets(s, &e.key.machine);
    let picker = (!targets.is_empty()).then(|| where_to(s, k, e, &targets, layer));
    if let Some(to) = e.to.clone() {
        let body = move_ask(s, k, e, &to, picker);
        Dialog::new("exporting", format!("Move {}", e.name))
            .description(format!(
                "Copies it to {to} in one go, and leaves it on {}, frozen.",
                e.key.machine
            ))
            .width(560.0)
            .fit()
            .open(true)
            .close_button(false)
            .on_close(actions::close_export)
            .child(body)
            .build(k, layer);
        return;
    }
    let running = e.running.is_some();
    let remote = s.machine(&e.key.machine).is_none_or(|m| m.remote);
    let field = TextInput::new(&e.dir)
        .label("Directory")
        .placeholder("~/kestrel-export")
        .width(None)
        .on_edit(|s: &mut App| match s.exporting.as_mut() {
            Some(e) => &mut e.dir,
            None => &mut s.scratch,
        })
        .on_submit(|s: &mut App, _| actions::export(s))
        .build(k)
        .key("export-dir");
    let mut place = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(field.grow(1.0).shrink());
    if !remote {
        place = place.child(
            Button::new("Choose…")
                .variant(ButtonVariant::Outline)
                .disabled(running)
                .on_press_tx(|_: &mut App, tx: &mut Tx| {
                    let options = FileDialogOptions {
                        title: "Where the export goes".into(),
                        ..FileDialogOptions::new()
                    };
                    tx.open_folder(options, |s: &mut App, result, _| {
                        let mut failed = None;
                        chosen(
                            result,
                            |p| actions::export_into(s, p),
                            |why| failed = Some(why),
                        );
                        if let (Some(why), Some(e)) = (failed, s.exporting.as_mut()) {
                            e.error = Some(why);
                        }
                    });
                })
                .build(k)
                .key("export-choose"),
        );
    }
    let mut body = col()
        .w_full()
        .padding(16.0)
        .pt(0.0)
        .gap(12.0)
        .children(picker)
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(para(k, "Directory"))
                .child(place),
        )
        .child(meta(
            k,
            format!(
                "A new directory on {}: a whole path, starting with / or with ~/.{}",
                e.key.machine,
                if remote {
                    ""
                } else {
                    " Choose… puts it in a folder you pick."
                }
            ),
        ))
        .child(
            Callout::new(Tone::Warning)
                .child(said(
                    k,
                    Tone::Warning,
                    "It will hold the database key in plain text beside the database. Anyone who \
                     can read the directory can read every memory: keep it where only you can, \
                     and delete it once it is imported.",
                ))
                .build(k)
                .key("export-key-warning"),
        );
    if let Some(id) = e.running {
        body = body.child(working(s, k, &e.key.machine, id, "Writing the export…"));
    }
    if let Some(why) = &e.error {
        body = body.child(error(
            k,
            "export-error",
            format!("Nothing was exported: {why}"),
        ));
    }
    body = body.child(buttons(vec![
        Button::new("Cancel")
            .variant(ButtonVariant::Ghost)
            .disabled(running)
            .on_press(actions::close_export)
            .build(k)
            .key("cancel-export"),
        Button::new("Export")
            .variant(ButtonVariant::Contrast)
            .disabled(running || e.dir.text.trim().is_empty())
            .on_press(actions::export)
            .build(k)
            .key("export"),
    ]));
    Dialog::new("exporting", format!("Export {}", e.name))
        .description(
            "Its soul.md, a copy of its memory and its key, in a new directory, to import on \
             another machine. The lore is not in it.",
        )
        .width(560.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(actions::close_export)
        .child(body)
        .build(k, layer);
}

// MOVE

const PICKER: &str = "export-where";

/// Export…'s picker: a directory on the companion's machine, or another
/// connected machine to move it to.
fn where_to(
    s: &App,
    k: &Kit,
    e: &crate::state::Exporting,
    targets: &[String],
    layer: &mut Vec<El>,
) -> El {
    let here = format!("A directory on {}", e.key.machine);
    let mut labels = vec![here.clone()];
    labels.extend(targets.iter().map(|t| format!("Move to {t}")));
    let current =
        e.to.as_ref()
            .map_or_else(|| here.clone(), |t| format!("Move to {t}"));
    Select::new(PICKER, &labels)
        .label("Export to")
        .width(320.0)
        .current(Some(current.as_str()))
        .open(s.menu == Some(PICKER))
        .on_toggle(|s: &mut App| {
            s.menu = if s.menu == Some(PICKER) {
                None
            } else {
                Some(PICKER)
            }
        })
        .on_close(|s: &mut App| s.menu = None)
        .on_choose(|s: &mut App, v: &str, _| {
            actions::export_to(s, v.strip_prefix("Move to ").map(str::to_owned))
        })
        .build(k, layer)
}

/// What a step of Move does, in the words of its question and its progress.
fn step_says(name: &str, from: &str, to: &str, step: MoveStep) -> String {
    match step {
        MoveStep::Download => format!("Download the embedding model on {to}."),
        MoveStep::Freeze => {
            format!("Freeze {name} on {from}, so nothing it learns there after the export is lost.")
        }
        MoveStep::Export => format!("Export it to a new directory in your home on {from}."),
        MoveStep::Copy if from == THIS_MAC || to == THIS_MAC => {
            format!("Copy that directory to {to} with `scp`.")
        }
        MoveStep::Copy => format!("Copy that directory to {to} with `scp`, through this Mac."),
        MoveStep::Import => format!("Import it on {to}, and open it there to check it."),
        MoveStep::Unfreeze => {
            format!("Unfreeze it on {to}: the copy arrives frozen, as it was exported.")
        }
        MoveStep::Remove => "Delete both export directories. If it did not open, they stay, and \
                             are named here."
            .into(),
    }
}

/// A numbered step, and how far it got when it runs.
fn step_row(k: &Kit, n: usize, mark: El, says: String) -> El {
    row()
        .w_full()
        .gap(8.0)
        .child(mark)
        .child(para(k, format!("{n}. {says}")).grow(1.0).shrink())
        .key(format!("move-step/{n}"))
}

fn move_ask(s: &App, k: &Kit, e: &crate::state::Exporting, to: &str, picker: Option<El>) -> El {
    let from = e.key.machine.as_str();
    let plan = actions::move_plan(s);
    let mut body = col()
        .w_full()
        .padding(16.0)
        .pt(0.0)
        .gap(12.0)
        .children(picker);
    match &plan {
        Some(MovePlan::Ready(steps)) => {
            let list = col()
                .w_full()
                .gap(6.0)
                .children(steps.iter().enumerate().map(|(i, step)| {
                    let mark = col().w(14.0);
                    step_row(k, i + 1, mark, step_says(&e.name, from, to, *step))
                }));
            body = body.child(list.key("move-steps"));
            if !steps.contains(&MoveStep::Freeze) {
                let why = if s.ever_opened(&e.key) {
                    format!(
                        "{} is frozen on {from} already, and stays so. The copy arrives frozen \
                         on {to} too: unfreeze it there from its Doctor tab.",
                        e.name
                    )
                } else {
                    format!(
                        "{} has never been opened, so it has no memory to freeze: the one on \
                            {from} starts its own if it is ever opened there.",
                        e.name
                    )
                };
                body = body.child(meta(k, why));
            }
            body = body.child(
                Callout::new(Tone::Neutral)
                    .child(said(
                        k,
                        Tone::Neutral,
                        format!(
                            "{} stays on {from}, frozen, as the copy to go back to: unfreezing it \
                                there undoes the move. If a step fails before the import opens it, \
                                Move unfreezes it again and says what it left where. Until the \
                                import, Cancel stops it.",
                            e.name
                        ),
                    ))
                    .build(k)
                    .key("move-note"),
            );
        }
        Some(MovePlan::Waiting(what)) => {
            body = body.child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(Spinner::new().size(12.0).build(k))
                    .child(meta(k, what.clone()))
                    .key("move-waiting"),
            );
        }
        Some(MovePlan::Refused(why)) => body = body.child(error(k, "move-refused", why.clone())),
        None => {}
    }
    body.child(buttons(vec![
        Button::new("Cancel")
            .variant(ButtonVariant::Ghost)
            .on_press(actions::close_export)
            .build(k)
            .key("cancel-export"),
        Button::new("Move")
            .variant(ButtonVariant::Contrast)
            .disabled(!matches!(plan, Some(MovePlan::Ready(_))))
            .on_press(actions::start_move)
            .build(k)
            .key("start-move"),
    ]))
}

/// Move at work, and once it is over, how it went.
pub fn moving(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(m) = &s.moving else {
        return;
    };
    let from = m.key.machine.as_str();
    let stopped_at = m.failed.as_ref().map(|_| m.at);
    let list = col()
        .w_full()
        .gap(6.0)
        .children(m.steps.iter().enumerate().map(|(i, step)| {
            let mark = if stopped_at == Some(i) {
                icon(&glyphs::CLOSE, 14.0).color(k.c.danger.fg)
            } else if i < m.at {
                icon(&glyphs::CHECK, 14.0).color(k.c.success.fg)
            } else if i == m.at && !m.over() {
                Spinner::new().size(14.0).build(k)
            } else {
                col().w(14.0)
            };
            step_row(k, i + 1, mark, step_says(&m.name, from, &m.to, *step))
        }))
        .key("move-steps");
    let mut body = col().w_full().padding(16.0).pt(0.0).gap(12.0).child(list);
    if !m.over() && m.failed.is_none() {
        body = body.child(move_bar(s, k, m));
    }
    if m.over() {
        body = body.child(move_outcome(k, m));
        if m.asking_leftovers {
            body = body.child(leftovers_ask(k, m));
        } else if !m.deleting.is_empty() {
            body = body.child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(Spinner::new().size(12.0).build(k))
                    .child(meta(k, "Deleting what it left…"))
                    .key("deleting-leftovers"),
            );
        }
    } else if m.unfreezing.is_some() {
        body = body.child(
            row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().size(12.0).build(k))
                .child(meta(k, format!("Unfreezing {} on {from}…", m.name))),
        );
    }
    let mut row_ = Vec::new();
    if m.over() {
        if m.offers_cleanup() && !m.asking_leftovers {
            row_.push(
                Button::new("Delete what it left…")
                    .variant(ButtonVariant::Outline)
                    .on_press(|s: &mut App| actions::ask_leftovers(s, true))
                    .build(k)
                    .key("ask-leftovers"),
            );
        }
        row_.push(
            Button::new("Close")
                .variant(ButtonVariant::Ghost)
                .disabled(!m.deleting.is_empty())
                .on_press(actions::close_move)
                .build(k)
                .key("close-move"),
        );
        if m.failed.is_none() && m.imported.is_some() {
            row_.push(
                Button::new(format!("Open {} on {}", m.name, m.to))
                    .variant(ButtonVariant::Contrast)
                    .on_press(actions::open_moved)
                    .build(k)
                    .key("open-moved"),
            );
        }
    } else {
        row_.push(
            Button::new(if m.cancelled { "Stopping…" } else { "Stop" })
                .variant(ButtonVariant::Ghost)
                .disabled(!m.cancellable())
                .on_press(actions::cancel_move)
                .build(k)
                .key("cancel-move"),
        );
    }
    body = body.child(buttons(row_));
    Dialog::new("moving", format!("Move {} to {}", m.name, m.to))
        .description(format!("From {from}, one step after another."))
        .width(560.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(actions::close_move)
        .child(body)
        .build(k, layer);
}

/// Delete what it left…'s question: each directory and its machine.
fn leftovers_ask(k: &Kit, m: &crate::state::Moving) -> El {
    let left: Vec<String> = m
        .left()
        .iter()
        .map(|(machine, dir)| format!("{dir} on {machine}"))
        .collect();
    Callout::new(Tone::Warning)
        .build(k)
        .key("leftovers-ask")
        .child(said(
            k,
            Tone::Warning,
            format!(
                "Delete {}? In each, the soul.md, companion.db and key go, then the directory if \
                 nothing else is in it. The databases are not kept as snapshots: {} on {} is \
                 whole without them.",
                left.join(" and "),
                m.name,
                m.key.machine
            ),
        ))
        .child(
            buttons(vec![
                Button::new("Keep them")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut App| actions::ask_leftovers(s, false))
                    .build(k)
                    .key("keep-leftovers"),
                Button::new("Delete")
                    .variant(ButtonVariant::Danger)
                    .control_size(ControlSize::Small)
                    .on_press(actions::delete_leftovers)
                    .build(k)
                    .key("delete-leftovers"),
            ])
            .mt(8.0),
        )
}

/// What each deletion of an export answered.
fn removals(k: &Kit, m: &crate::state::Moving) -> Vec<El> {
    m.removed
        .iter()
        .map(|(machine, removed)| {
            meta(
                k,
                match removed {
                    Ok(r) if r.left.is_empty() => format!("Deleted the export on {machine}."),
                    Ok(r) => format!(
                        "Deleted the export's files on {machine}; {} stayed, so its directory did \
                         too.",
                        r.left.join(", ")
                    ),
                    Err(why) => format!("The export on {machine} was not deleted: {why}"),
                },
            )
        })
        .collect()
}

/// One status line and a bar: the steps done, and the step at work as far
/// as it says.
fn move_bar(s: &App, k: &Kit, m: &crate::state::Moving) -> El {
    let machine = m.step_machine();
    let progress = m.running.and_then(|id| {
        s.machine(machine)
            .and_then(|mm| mm.client.as_ref())
            .and_then(|c| {
                c.all_pending()
                    .find(|(pending, _)| *pending == id)
                    .and_then(|(_, p)| p.progress.clone())
            })
    });
    let inner = progress
        .as_ref()
        .and_then(|p| Some(p.done? as f32 / p.total.filter(|t| *t > 0)? as f32))
        .unwrap_or(0.0)
        .min(1.0);
    let share = (m.at as f32 + inner) / m.steps.len().max(1) as f32;
    let line = match (m.step(), &progress) {
        (_, Some(p)) => p.message.clone(),
        (Some(MoveStep::Copy), None) => {
            let args = actions::scp_args(
                &m.key.machine,
                m.from_dir.as_deref().unwrap_or_default(),
                &m.to,
            );
            format!("Copying: `scp {}`", args.join(" "))
        }
        (Some(step), None) => step_says(&m.name, &m.key.machine, &m.to, step),
        (None, None) => String::new(),
    };
    col()
        .w_full()
        .gap(6.0)
        .child(Bar::new(Some(share)).build(k))
        .child(meta(k, line))
        .key("move-progress")
}

/// How the move ended: moved, imported unchecked, or stopped and what it left.
fn move_outcome(k: &Kit, m: &crate::state::Moving) -> El {
    let from = m.key.machine.as_str();
    let left: Vec<String> = m
        .left()
        .iter()
        .map(|(machine, dir)| format!("{dir} on {machine}"))
        .collect();
    let left_says = |left: &[String]| {
        format!(
            "Left in place: {}. Each holds the database key in plain text: delete it once you no \
                longer need it.",
            left.join(" and ")
        )
    };
    if let Some(why) = &m.failed {
        let mut notes = vec![para(k, format!("Stopped: {why}"))];
        if m.imported.is_none() {
            notes.push(meta(k, format!("Nothing was imported on {}.", m.to)));
        }
        notes.push(meta(
            k,
            match (&m.unfroze, m.froze) {
                (Some(Ok(())), _) => format!("{} is unfrozen on {from} again.", m.name),
                (Some(Err(why)), _) => format!(
                    "{} is still frozen on {from}: the unfreeze failed ({why}). Unfreeze it from \
                        its Doctor tab.",
                    m.name
                ),
                (None, false) => format!("{} on {from} is as it was.", m.name),
                (None, true) => String::new(),
            },
        ));
        notes.extend(removals(k, m));
        if !left.is_empty() {
            notes.push(meta(k, left_says(&left)));
        }
        return Callout::new(Tone::Danger)
            .build(k)
            .key("move-failed")
            .children(notes);
    }
    let Some(done) = &m.imported else {
        return meta(k, "");
    };
    let (tone, says) = match &done.check {
        Check::Opened => (
            Tone::Success,
            format!("Moved {} to {} and opened it there.", m.name, m.to),
        ),
        Check::Reembed { stored } => (
            Tone::Warning,
            format!(
                "Moved {} to {}. Its vectors were made by {stored}, another embedding model than \
                    {}'s: its page there offers to rebuild them with Doctor on.",
                m.name, m.to, m.to
            ),
        ),
        Check::Unchecked { why } => (
            Tone::Warning,
            format!(
                "Imported {} on {}, but it was not opened to check it: {why}. The exports stay \
                    until it opens there.",
                m.name, m.to
            ),
        ),
    };
    let mut notes = vec![
        para(k, says),
        meta(
            k,
            format!(
                "{} stays on {from}, frozen: unfreezing it there undoes the move.",
                m.name
            ),
        ),
    ];
    let to = &m.to;
    let frozen_there = match (&m.thawed, &done.check) {
        (Some(Err(why)), _) => Some(format!(
            "The copy is still frozen on {to}: the unfreeze failed ({why}). Unfreeze it from its \
             Doctor tab there."
        )),
        (None, Check::Reembed { .. }) if m.froze => Some(format!(
            "The copy arrived frozen: unfreeze it on {to} from its Doctor tab once its vectors \
             are rebuilt."
        )),
        (None, Check::Unchecked { .. }) if m.froze => Some(format!(
            "The copy arrived frozen: once it opens on {to}, unfreeze it there from its Doctor \
             tab."
        )),
        (None, _) if m.frozen_before => Some(format!(
            "It was frozen on {from} before the move, so the copy arrived frozen on {to} and \
             stays so until you unfreeze it there."
        )),
        _ => None,
    };
    notes.extend(frozen_there.map(|t| meta(k, t)));
    notes.extend(removals(k, m));
    if !left.is_empty() {
        notes.push(meta(k, left_says(&left)));
    }
    if !done.missing_lore.is_empty() {
        notes.push(meta(
            k,
            format!(
                "{} Copy the missing entries into {} on {}.",
                done.missing_lore.join(" "),
                done.lore_dir,
                m.to
            ),
        ));
    }
    Callout::new(tone).build(k).key("moved").children(notes)
}

// IMPORT

pub fn import(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(i) = &s.importing else {
        return;
    };
    let body = match &i.imported {
        None => import_ask(s, k, i),
        Some(_) => imported(s, k, i),
    };
    Dialog::new("importing", format!("Import on {}", i.machine))
        .description(
            "A companion from an export directory on the machine, set up beside the others. It \
             never writes over one that is here.",
        )
        .width(560.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(|s: &mut App| {
            if s.importing
                .as_ref()
                .is_some_and(|i| i.running.is_none() && !matches!(i.removal, Removal::Running(_)))
            {
                s.importing = None;
            }
        })
        .child(body)
        .build(k, layer);
}

fn import_ask(s: &App, k: &Kit, i: &crate::state::Importing) -> El {
    let running = i.running.is_some();
    let remote = s.machine(&i.machine).is_none_or(|m| m.remote);
    let field = TextInput::new(&i.dir)
        .label("Export directory")
        .placeholder("~/kestrel-export")
        .width(None)
        .on_edit(|s: &mut App| match s.importing.as_mut() {
            Some(i) => &mut i.dir,
            None => &mut s.scratch,
        })
        .on_submit(|s: &mut App, _| actions::import(s))
        .build(k)
        .key("import-dir");
    let mut place = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(field.grow(1.0).shrink());
    if !remote {
        place = place.child(
            Button::new("Choose…")
                .variant(ButtonVariant::Outline)
                .disabled(running)
                .on_press_tx(|_: &mut App, tx: &mut Tx| {
                    let options = FileDialogOptions {
                        title: "The export directory".into(),
                        ..FileDialogOptions::new()
                    };
                    tx.open_folder(options, |s: &mut App, result, _| {
                        let mut failed = None;
                        chosen(
                            result,
                            |p| actions::import_from(s, p),
                            |why| failed = Some(why),
                        );
                        if let (Some(why), Some(i)) = (failed, s.importing.as_mut()) {
                            i.error = Some(why);
                        }
                    });
                })
                .build(k)
                .key("import-choose"),
        );
    }
    let mut body = col()
        .w_full()
        .padding(16.0)
        .pt(0.0)
        .gap(12.0)
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(para(k, "Export directory"))
                .child(place),
        )
        .child(meta(
            k,
            format!(
                "On {}: a whole path, starting with / or with ~/. Copy the export there first.",
                i.machine
            ),
        ));
    if let Some(id) = i.running {
        body = body.child(working(s, k, &i.machine, id, "Importing…"));
    }
    if let Some(why) = &i.error {
        body = body.child(error(
            k,
            "import-error",
            format!("Nothing was imported: {why}"),
        ));
    }
    body.child(buttons(vec![
        Button::new(if running { "Stop" } else { "Cancel" })
            .variant(ButtonVariant::Ghost)
            .on_press(actions::cancel_import)
            .build(k)
            .key("cancel-import"),
        Button::new("Import")
            .variant(ButtonVariant::Contrast)
            .disabled(running || i.dir.text.trim().is_empty())
            .on_press(actions::import)
            .build(k)
            .key("import"),
    ]))
}

/// How the import went, and Delete the export… once it opened.
fn imported(s: &App, k: &Kit, i: &crate::state::Importing) -> El {
    let done = i.imported.as_ref().expect("shown once imported");
    let (tone, says) = match &done.check {
        Check::Opened => (
            Tone::Success,
            format!(
                "Imported {} and opened it: the key fits and the copy is whole.",
                done.name
            ),
        ),
        Check::Unchecked { why } => (
            Tone::Warning,
            format!(
                "Imported {}, but it was not opened to check it: {why}. It is checked the first \
                 time it opens.",
                done.name
            ),
        ),
        Check::Reembed { stored } => (
            Tone::Warning,
            format!(
                "Imported {}. Its vectors were made by {stored}, another embedding model than \
                 this machine's: its page offers to rebuild them before it opens.",
                done.name
            ),
        ),
    };
    let mut body = col().w_full().padding(16.0).pt(0.0).gap(12.0).child(
        Callout::new(tone)
            .build(k)
            .key("imported")
            .child(para(k, says))
            .child(meta(k, format!("Its soul.md is {}.", done.soul))),
    );
    if !done.missing_lore.is_empty() {
        body = body.child(
            Callout::new(Tone::Neutral)
                .build(k)
                .key("missing-lore")
                .children(done.missing_lore.iter().map(|l| para(k, l.clone())))
                .child(meta(
                    k,
                    format!("Copy the missing entries into {}.", done.lore_dir),
                )),
        );
    }
    let busy = matches!(i.removal, Removal::Running(_));
    let mut actions_row = vec![
        Button::new("Close")
            .variant(ButtonVariant::Ghost)
            .disabled(busy)
            .on_press(|s: &mut App| s.importing = None)
            .build(k)
            .key("close-import"),
    ];
    match &i.removal {
        Removal::None if done.check == Check::Opened => actions_row.insert(
            0,
            Button::new("Delete the export…")
                .variant(ButtonVariant::Outline)
                .on_press(|s: &mut App| actions::ask_remove(s, true))
                .build(k)
                .key("ask-remove"),
        ),
        Removal::Asking => {
            body = body.child(
                Callout::new(Tone::Warning)
                    .build(k)
                    .key("remove-ask")
                    .child(para(
                        k,
                        format!(
                            "Delete {}? Its soul.md, companion.db and key go, then the \
                             directory if nothing else is in it. The imported companion stays, \
                             and the export's database is kept as one of its snapshots on {}, \
                             to go back to from its Doctor tab, unless config.toml's \
                             [snapshots] keep is 0.",
                            i.from, i.machine
                        ),
                    ))
                    .child(
                        buttons(vec![
                            Button::new("Keep it")
                                .variant(ButtonVariant::Ghost)
                                .control_size(ControlSize::Small)
                                .on_press(|s: &mut App| actions::ask_remove(s, false))
                                .build(k)
                                .key("keep-export"),
                            Button::new("Delete")
                                .variant(ButtonVariant::Danger)
                                .control_size(ControlSize::Small)
                                .on_press(actions::remove_export)
                                .build(k)
                                .key("remove-export"),
                        ])
                        .mt(8.0),
                    ),
            );
        }
        Removal::Running(id) => body = body.child(working(s, k, &i.machine, *id, "Deleting…")),
        Removal::Done(r) => {
            let says = if r.left.is_empty() {
                format!("Deleted the export at {}.", i.from)
            } else {
                format!(
                    "Deleted its three files. {} {} in {}, so the directory stays.",
                    r.left.join(", "),
                    if r.left.len() == 1 {
                        "is still"
                    } else {
                        "are still"
                    },
                    i.from
                )
            };
            let kept = match &r.kept {
                Some(snapshot) => format!(
                    "Its database is kept as {}'s snapshot of {} UTC, on its Doctor tab.",
                    done.name,
                    crate::text::utc(snapshot.taken_at)
                ),
                None => "Its database was not kept: nothing here can bring it back.".to_owned(),
            };
            body = body.child(
                Callout::new(Tone::Neutral)
                    .build(k)
                    .key("removed")
                    .child(para(k, says))
                    .child(meta(k, kept)),
            );
        }
        Removal::Failed(why) => {
            body = body.child(error(
                k,
                "remove-error",
                format!("The export was not deleted: {why}"),
            ))
        }
        Removal::None => {}
    }
    actions_row.push(
        Button::new(format!("Open {}", done.name))
            .variant(ButtonVariant::Contrast)
            .disabled(busy)
            .on_press(actions::open_imported)
            .build(k)
            .key("open-imported"),
    );
    body.child(buttons(actions_row))
}
