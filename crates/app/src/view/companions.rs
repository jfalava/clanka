//! Making, moving and reading companions: the + menu on a machine, New
//! companion, Export…, Import… with Delete the export…, and Find Tics….

use super::parts::{meta, para};
use crate::actions;
use crate::state::{App, Removal};
use clanka_protocol::model::{Check, TicKind};
use jfalava_ui_rune::{Callout, Tone};
use rune::{El, FileDialogOptions, FileDialogResult, Tx, col, row};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, IconButton, IconButtonVariant, Kit, Menu, MenuItem,
    Progress as Bar, Spinner, TextArea, TextInput, glyphs,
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
        .text(k, text)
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
                .text(
                    k,
                    "It will hold the database key in plain text beside the database. Anyone who \
                     can read the directory can read every memory: keep it where only you can, \
                     and delete it once it is imported.",
                )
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
                             directory if nothing else is in it. The imported companion stays.",
                            i.from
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
            body = body.child(
                Callout::new(Tone::Neutral)
                    .build(k)
                    .key("removed")
                    .child(para(k, says)),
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

// FIND TICS

/// A tic's kind in words, as `clanka tics` names it.
fn tic_name(kind: TicKind) -> &'static str {
    match kind {
        TicKind::Negation => "Negation-first reveal",
        TicKind::Label => "Significance label",
        TicKind::Fragments => "Clipped fragments",
        TicKind::Maxim => "Closing maxim",
    }
}

/// What to write instead, as `clanka tics` says it.
fn tic_instead(kind: TicKind) -> &'static str {
    match kind {
        TicKind::Negation => "Say what it is without first saying what it is not.",
        TicKind::Label => "Say the thing without calling it the real, whole or only one.",
        TicKind::Fragments => "Write whole sentences.",
        TicKind::Maxim => "End on something said to the person, not a general truth.",
    }
}

pub fn tics(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(t) = &s.tics else {
        return;
    };
    let field = TextArea::new(&t.reply)
        .label("A reply")
        .placeholder("Paste one reply a model wrote.")
        .width(None)
        .rows(7)
        .on_edit(|s: &mut App| match s.tics.as_mut() {
            Some(t) => &mut t.reply,
            None => &mut s.scratch,
        })
        .build(k)
        .key("tics-reply");
    let found = match (&t.found.value, &t.found.error, t.found.loading) {
        (_, _, Some(_)) => row()
            .gap(8.0)
            .center_y()
            .child(Spinner::new().size(12.0).build(k))
            .child(meta(k, "Reading…")),
        (_, Some(why), None) => error(k, "tics-error", format!("It could not be read: {why}")),
        (Some(replies), None, None) => {
            let tics: Vec<_> = replies.iter().flat_map(|r| &r.tics).collect();
            if tics.is_empty() {
                Callout::new(Tone::Success)
                    .text(k, "No tics in this reply.")
                    .build(k)
            } else {
                Callout::new(Tone::Neutral)
                    .build(k)
                    .child(para(
                        k,
                        crate::text::plural(tics.len(), "tic", "tics") + ":",
                    ))
                    .children(tics.iter().map(|tic| {
                        col()
                            .w_full()
                            .gap(2.0)
                            .mt(6.0)
                            .child(para(k, format!("{}: “{}”", tic_name(tic.kind), tic.quote)))
                            .child(meta(k, tic_instead(tic.kind)))
                    }))
            }
        }
        (None, None, None) => meta(
            k,
            "The shapes of sentence a model repeats: a reveal that first says what something is \
             not, a significance label, clipped fragments, a closing maxim.",
        ),
    };
    let body = col()
        .w_full()
        .padding(16.0)
        .pt(0.0)
        .gap(12.0)
        .child(field)
        .child(found.key("tics-found"))
        .child(buttons(vec![
            Button::new("Close")
                .variant(ButtonVariant::Ghost)
                .on_press(actions::close_tics)
                .build(k)
                .key("close-tics"),
            Button::new("Find tics")
                .variant(ButtonVariant::Contrast)
                .disabled(t.reply.text.trim().is_empty() || t.found.loading.is_some())
                .on_press(actions::find_tics)
                .build(k)
                .key("find-tics"),
        ]));
    Dialog::new("tics", "Find tics")
        .description("One reply at a time, read on this Mac.")
        .width(600.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(actions::close_tics)
        .child(body)
        .build(k, layer);
}
