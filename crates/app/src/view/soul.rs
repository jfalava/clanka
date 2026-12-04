//! The Soul tab: the persona choices when the persona changed, editing the
//! soul.md in the user's own editor, what the lint says, and the persona the
//! chat model gets. It reads the soul.md, not the database, so it shows a
//! companion that was never opened; the choices, which open the database, are
//! left out there. Fork is always offered, as `clanka soul fork` always works.

use super::parts::{meta, nothing, notice, para, scroll, section};
use crate::actions;
use crate::editor::{self, Edit, EditState, Target};
use crate::state::{App, Asking, Open};
use crate::text;
use jfalava_ui_rune::{Callout, SettingsGroup, SettingsRow, Tone};
use rune::{El, TextEdit, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Spinner};

pub fn tab(s: &App, open: &Open, k: &Kit) -> El {
    let opened = s.ever_opened(&open.key);
    let overview = open.overview.value.as_ref();
    let busy = open.repairing();
    let mut c = col().key("soul").w_full().gap(24.0);

    if let Some(o) = overview.filter(|_| opened) {
        if o.archived {
            c = c.child(
                SettingsGroup::titled("A fork that did not finish")
                    .row(
                        SettingsRow::new("Finish the fork")
                            .description(
                                "This memory is archived, but the soul.md still names it: a \
                                 fork stopped partway. Forking again gives the soul.md its new \
                                 ID.",
                            )
                            .control(fork_button(k, busy, "Finish the fork…")),
                    )
                    .build(k)
                    .key("soul-archived"),
            );
        } else if o.persona_changed || open.update_stopped() {
            let mut group = SettingsGroup::titled(if o.persona_changed {
                "The persona changed"
            } else {
                "The update stopped partway"
            });
            if o.persona_changed {
                group = group.row(
                    SettingsRow::new("Continue")
                        .description(
                            "Keep every memory as it was felt, and write new ones under the new \
                             persona. Instant.",
                        )
                        .control(
                            Button::new("Continue…")
                                .variant(ButtonVariant::Contrast)
                                .disabled(busy)
                                .on_press(|s: &mut App| actions::ask_soul(s, Asking::Continue))
                                .build(k)
                                .key("ask-continue"),
                        ),
                );
            }
            let update = match &o.model {
                Some(model) if o.persona_changed => format!(
                    "Have {model} re-read every memory under the new persona, a batch at a \
                     time. The memory is frozen meanwhile."
                ),
                Some(model) => format!(
                    "The persona is accepted, and the memory stays frozen until {model} has \
                     re-read the rest. Run it again, or unfreeze in the Doctor tab to keep the \
                     memories as they are."
                ),
                None => "Needs a [model] in config.toml for this companion.".into(),
            };
            group = group.row(
                SettingsRow::new("Update").description(update).control(
                    Button::new("Update…")
                        .variant(ButtonVariant::Outline)
                        .disabled(busy || o.model.is_none())
                        .on_press(|s: &mut App| actions::ask_soul(s, Asking::Update))
                        .build(k)
                        .key("ask-update"),
                ),
            );
            if o.persona_changed {
                group = group.row(
                    SettingsRow::new("Fork")
                        .description(
                            "Archive this memory and start a new companion from the soul.md, \
                             with no memories.",
                        )
                        .control(fork_button(k, busy, "Fork…")),
                );
            }
            c = c.child(group.build(k).key("soul-choices"));
        }
    }

    c = c.child(editing(s, open, k));
    c = c.child(section(k, "Lint", lint(open, k)).key("soul-lint"));
    c = c.child(section(k, "Persona", persona(open, k)).key("soul-persona"));

    let settled = overview.is_some_and(|o| !o.archived && !o.persona_changed);
    if opened && settled {
        c = c.child(
            SettingsGroup::titled("Start over")
                .row(
                    SettingsRow::new("Fork")
                        .description(
                            "Archive this memory, read-only for good, and start a new companion \
                             from this soul.md with no memories.",
                        )
                        .control(fork_button(k, busy, "Fork…")),
                )
                .build(k)
                .key("soul-start-over"),
        );
    }
    scroll("soul-tab", c)
}

fn fork_button(k: &Kit, busy: bool, title: &str) -> El {
    Button::new(title.to_owned())
        .variant(ButtonVariant::Outline)
        .disabled(busy)
        .on_press(|s: &mut App| {
            actions::ask_soul(
                s,
                Asking::Fork {
                    typed: TextEdit::new(""),
                },
            )
        })
        .build(k)
        .key("ask-fork")
}

/// Edit soul.md… and Guide, or the edit at work.
fn editing(s: &App, open: &Open, k: &Kit) -> El {
    let guide = Button::new("Guide")
        .variant(ButtonVariant::Ghost)
        .on_press(actions::show_guide)
        .build(k)
        .key("show-guide");
    let edit = s.editing.as_ref();
    let here = edit.filter(|e| e.is(&open.key.machine, &Target::Soul(open.key.companion)));
    if let Some(edit) = here {
        return session(edit, k, false);
    }
    let elsewhere = edit.map(|e| e.name.clone());
    let r = row().w_full().gap(8.0).center_y().child(
        Button::new("Edit soul.md…")
            .variant(ButtonVariant::Contrast)
            .disabled(elsewhere.is_some())
            .on_press(editor::begin_soul)
            .build(k)
            .key("edit-soul"),
    );
    col()
        .w_full()
        .gap(8.0)
        .child(r.child(guide))
        .child(match elsewhere {
            Some(name) => meta(k, format!("Finish editing {name} first.")),
            None => meta(
                k,
                "Opens in the editor set in Settings, else your shell's `$VISUAL`, else \
                 `$EDITOR` in Terminal. Each save is checked and written back; one that would \
                 break the soul.md is refused.",
            ),
        })
        .key("soul-edit")
}

/// An edit in the user's editor, of a soul.md or a lore entry: where it is,
/// a refusal with the copy to fix, or the copy kept when it ended. `narrow`
/// puts the buttons under the text, as the lore entry's pane needs.
pub(super) fn session(edit: &Edit, k: &Kit, narrow: bool) -> El {
    let word = edit.target.file_word();
    let copy = |file: &Option<std::path::PathBuf>| {
        file.as_ref()
            .map(|f| format!(" Your edit is in {}.", f.display()))
            .unwrap_or_default()
    };
    let (tone, title, body): (Tone, String, String) = match &edit.state {
        EditState::Reading => (Tone::Neutral, format!("Reading the {word}…"), String::new()),
        EditState::Open => {
            let in_ = if edit.how.is_empty() {
                String::new()
            } else {
                format!(" in {}", edit.how)
            };
            let saved = match edit.saves {
                0 => "Save in the editor to write it back.".to_owned(),
                n => format!("{} written back.", text::plural(n, "save", "saves")),
            };
            (Tone::Neutral, format!("Editing{in_}"), saved)
        }
        EditState::Refused(why) => (
            Tone::Danger,
            "That save was not written".into(),
            format!(
                "{}. Fix the edit and save again.{}",
                why.trim_end_matches('.'),
                copy(&edit.file)
            ),
        ),
        EditState::Kept { file, stale: true } => (
            Tone::Warning,
            "The edit is kept, not written".into(),
            format!(
                "The {word} changed on {} since this edit started, so no save of it can be \
                 written. Your edit is in {}: edit the {word} again to start from it as it is \
                 now, and bring your changes over.",
                edit.machine,
                file.display()
            ),
        ),
        EditState::Kept { file, stale: false } => (
            Tone::Warning,
            "The refused edit is kept".into(),
            format!(
                "The {word} is as it was. Your edit is in {}.",
                file.display()
            ),
        ),
        EditState::Failed(why) => (Tone::Danger, "The edit could not start".into(), why.clone()),
    };
    let ink = match tone {
        Tone::Danger => k.c.danger.fg,
        Tone::Warning => k.c.warning.fg,
        _ => k.c.text_base,
    };
    let mut head = row().gap(8.0).center_y();
    if edit.saving.is_some() || edit.state == EditState::Reading {
        head = head.child(Spinner::new().size(12.0).build(k));
    }
    head = head.child(para(k, title).font(k.ty.ui_medium).color(ink));
    let mut buttons = row().gap(8.0);
    // An editor quit with the refused save can be opened on the copy again.
    if matches!(edit.state, EditState::Refused(_)) && edit.file.is_some() {
        buttons = buttons.child(
            Button::new("Open Again")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(editor::reopen)
                .build(k)
                .key("edit-reopen"),
        );
    }
    buttons = buttons.child(
        Button::new(
            if matches!(edit.state, EditState::Open | EditState::Refused(_)) {
                "Done"
            } else {
                "Dismiss"
            },
        )
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .on_press(editor::done)
        .build(k)
        .key("edit-done"),
    );
    let text = col()
        .gap(4.0)
        .child(head)
        .children((!body.is_empty()).then(|| para(k, body)));
    let inside = if narrow {
        col().w_full().gap(10.0).child(text.w_full()).child(buttons)
    } else {
        row()
            .w_full()
            .gap(12.0)
            .items_start()
            .child(text.grow(1.0).shrink())
            .child(buttons)
    };
    Callout::new(tone)
        .build(k)
        .key("edit-session")
        .child(inside)
}

fn lint(open: &Open, k: &Kit) -> El {
    let Some(l) = &open.lint.value else {
        return match &open.lint.error {
            Some(error) => nothing(k, format!("The soul.md could not be linted: {error}")),
            None => meta(k, "Reading…"),
        };
    };
    let summary = format!(
        "{} ({}, {})",
        if l.valid { "ok" } else { "invalid" },
        text::plural(l.core_values, "core value", "core values"),
        text::plural(l.warnings.len(), "warning", "warnings")
    );
    let mut c = col()
        .w_full()
        .gap(8.0)
        .child(
            para(k, summary)
                .font(k.ty.ui_medium)
                .color(if l.valid {
                    k.c.text_base
                } else {
                    k.c.danger.fg
                })
                .key("lint-summary"),
        )
        .children(
            l.warnings
                .iter()
                .map(|w| notice(k, Tone::Warning, w.clone())),
        )
        .children(l.notes.iter().map(|n| meta(k, format!("Note: {n}"))));
    if l.valid {
        c = c.child(meta(
            k,
            format!(
                "The persona is about {} tokens on every chat turn; writing memory after a turn \
                 sends about {} (persona, instructions and actions).",
                l.chat_tokens, l.memory_tokens
            ),
        ));
    }
    c
}

fn persona(open: &Open, k: &Kit) -> El {
    let Some(persona) = &open.persona.value else {
        return match &open.persona.error {
            Some(error) => nothing(k, format!("The persona could not be read: {error}")),
            None => meta(k, "Reading…"),
        };
    };
    col()
        .w_full()
        .gap(8.0)
        .child(meta(
            k,
            "What the chat model gets: the soul.md without its frontmatter and comments, ending \
             with the paragraph clanka adds to every persona (\"You are talking, not \
             interviewing…\"), which is not in the file.",
        ))
        .child(
            col()
                .w_full()
                .padding(16.0)
                .gap(10.0)
                .radius(k.radius.md)
                .border(1.0, k.c.border_weak)
                .children(
                    persona
                        .split("\n\n")
                        .filter(|p| !p.trim().is_empty())
                        .map(|p| para(k, p.trim().to_owned())),
                )
                .key("persona-text"),
        )
}
