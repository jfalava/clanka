//! The question asked before a repair, with the core's own plan for a delete
//! or a rollback, and the dialog that adds a machine.

use super::parts::{meta, para};
use crate::actions;
use crate::state::{App, Asking, Data, Open};
use crate::text;
use clanka_protocol::model::{Level, Memory};
use jfalava_ui_rune::{Callout, Tone};
use rune::{El, col, row, text as label};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, Spinner, TextInput};

/// How many of the memories a question names it also quotes.
const QUOTED: usize = 4;

fn quoted(k: &Kit, chosen: &[&Memory]) -> El {
    let mut c = col().w_full().gap(4.0);
    for m in chosen.iter().take(QUOTED) {
        c = c.child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    label(format!("#{}", m.id))
                        .font(k.ty.small.mono())
                        .color(k.c.text_muted),
                )
                .child(
                    label(m.interpretation.clone())
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                ),
        );
    }
    if chosen.len() > QUOTED {
        c = c.child(meta(k, format!("and {} more", chosen.len() - QUOTED)));
    }
    c
}

fn ids_line(k: &Kit, what: &str, ids: &[i64]) -> Option<El> {
    (!ids.is_empty()).then(|| para(k, format!("{what}: {}", text::numbers(ids))))
}

/// The plan box: waiting for it, why it could not be worked out, or what it says.
fn plan<T>(k: &Kit, data: &Data<T>, says: impl FnOnce(&T) -> El) -> El {
    if let Some(error) = &data.error {
        return Callout::new(Tone::Danger)
            .text(
                k,
                format!("What this would do could not be worked out, so it cannot run: {error}"),
            )
            .build(k);
    }
    match &data.value {
        Some(value) if data.loading.is_none() => says(value).key("plan"),
        _ => Callout::new(Tone::Neutral).build(k).child(
            row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().size(12.0).build(k))
                .child(meta(k, "Working out what this would do…")),
        ),
    }
}

struct Question {
    title: String,
    description: String,
    body: Vec<El>,
    action: String,
    danger: bool,
}

fn question(open: &Open, k: &Kit) -> Option<Question> {
    let o = open.overview.value.as_ref()?;
    let among = |ids: &[i64]| -> Vec<&Memory> {
        open.memories
            .value
            .iter()
            .flatten()
            .filter(|m| ids.contains(&m.id))
            .collect()
    };
    let memories = |n: usize| text::plural(n, "memory", "memories");
    Some(match open.asking.as_ref()? {
        Asking::EndSession if o.session == clanka_protocol::model::Session::Dream => Question {
            title: "Drop the open dream?".into(),
            description: "The dream ends here and nothing of it is kept.".into(),
            body: Vec::new(),
            action: "Drop it".into(),
            danger: true,
        },
        Asking::EndSession => Question {
            title: "End the open conversation?".into(),
            description: "It ends without a night: no episode is written and nothing drifts. \
                          Memories already written from it stay, and the next message starts a \
                          new conversation."
                .into(),
            body: Vec::new(),
            action: "End it".into(),
            danger: false,
        },
        Asking::Delete { ids, plan: p } => {
            let chosen = among(ids);
            let seared = chosen.iter().filter(|m| m.level == Level::Seared).count();
            let mut body = vec![quoted(k, &chosen)];
            if seared > 0 {
                body.push(
                    para(
                        k,
                        format!(
                            "{seared} of them {} seared, the level that never fades or changes.",
                            if seared == 1 { "is" } else { "are" }
                        ),
                    )
                    .color(k.c.danger.fg),
                );
            }
            body.push(plan(k, p, |d| {
                let turns = if d.turns.is_empty() {
                    "No turn leaves the transcript with them.".to_owned()
                } else {
                    format!(
                        "{} the transcript with them: {}.",
                        text::plural(d.turns.len(), "turn leaves", "turns leave"),
                        text::numbers(&d.turns)
                    )
                };
                Callout::new(Tone::Neutral)
                    .build(k)
                    .child(para(k, turns))
                    .children(ids_line(
                        k,
                        "Current again, once what replaced them is gone",
                        &d.restored,
                    ))
            }));
            Question {
                title: format!("Delete {} for good?", memories(ids.len())),
                description: "There is no undo. Each goes with its history and with the turns \
                              only it cites, so what was said there leaves the transcript too."
                    .into(),
                body,
                action: format!("Delete {}", memories(ids.len())),
                danger: true,
            }
        }
        Asking::Reread { ids } => {
            let left = open.rereadable();
            let mut body = vec![quoted(k, &among(ids))];
            let skipped: Vec<El> = [
                ids_line(k, "Skipped, seared and never changed", &left.seared),
                ids_line(k, "Skipped, they cite no turns to re-read", &left.uncited),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !skipped.is_empty() {
                body.push(Callout::new(Tone::Neutral).build(k).children(skipped));
            }
            let model = o.model.clone().unwrap_or_else(|| "The model".into());
            Question {
                title: format!("Have {} re-read by {model}?", memories(ids.len())),
                description: format!(
                    "{model} reads the turns each was written from and writes how {} sees it \
                     now. The old text stays in each memory's history. Cancel stops it only \
                     before the model is asked.",
                    o.name
                ),
                body,
                action: "Re-read".into(),
                danger: false,
            }
        }
        Asking::Rollback {
            entry,
            plan: p,
            typed,
        } => {
            let at = text::utc(entry.created_at);
            let target = match entry.target_id {
                Some(id) => format!("{} #{id}", entry.target),
                None => entry.target.clone(),
            };
            let field = TextInput::new(typed)
                .label(format!("Type {} to roll back", o.name))
                .placeholder(o.name.clone())
                .width(None)
                .on_edit(
                    |s: &mut App| match s.open.as_mut().and_then(|o| o.asking.as_mut()) {
                        Some(Asking::Rollback { typed, .. }) => typed,
                        _ => &mut s.scratch,
                    },
                )
                .on_submit(|s: &mut App, _| actions::confirm(s))
                .build(k)
                .key("typed-name");
            Question {
                title: "Roll back to before this write?".into(),
                description: format!(
                    "Every write to the memory from {at} UTC on is undone. There is no undo. \
                     What was said and the write log are kept."
                ),
                body: vec![
                    label(format!("{at}  {}  {}  {target}", entry.actor, entry.action))
                        .font(k.ty.small.mono())
                        .color(k.c.text_muted),
                    plan(k, p, |r| {
                        let r = &r.plan;
                        Callout::new(Tone::Neutral)
                            .build(k)
                            .child(para(k, format!("{}.", text::rollback_summary(r))))
                            .children(ids_line(k, "Removed", &r.removed))
                            .children(ids_line(k, "Restored", &r.restored))
                            .children(ids_line(k, "Reopened", &r.reopened))
                            .children(ids_line(k, "Seared, so left as they are", &r.kept_seared))
                    }),
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(para(k, format!("Type {} to roll back", o.name)))
                        .child(field),
                ],
                action: "Roll back".into(),
                danger: true,
            }
        }
    })
}

pub fn confirm(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(open) = &s.open else {
        return;
    };
    let Some(q) = question(open, k) else {
        return;
    };
    let actions_row = row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_press(actions::dismiss)
                .build(k)
                .key("dismiss"),
        )
        .child(
            Button::new(q.action)
                .variant(if q.danger {
                    ButtonVariant::Danger
                } else {
                    ButtonVariant::Contrast
                })
                .disabled(!open.confirmable())
                .on_press(actions::confirm)
                .build(k)
                .key("confirm"),
        );
    Dialog::new("ask", q.title)
        .description(q.description)
        .width(520.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(actions::dismiss)
        .child(
            col()
                .w_full()
                .padding(16.0)
                .pt(0.0)
                .gap(12.0)
                .children(q.body)
                .child(actions_row),
        )
        .build(k, layer);
}

/// The Add a machine dialog, in the window it was asked for from: the main
/// window's sidebar, or Settings' Machines (`in_settings`).
pub fn add_machine(s: &App, k: &Kit, layer: &mut Vec<El>, in_settings: bool) {
    let Some(adding) = s.adding.as_ref().filter(|a| a.in_settings == in_settings) else {
        return;
    };
    let field = TextInput::new(&adding.target)
        .label("SSH target")
        .placeholder("A Host from ~/.ssh/config, or user@host")
        .width(None)
        .on_edit(|s: &mut App| match s.adding.as_mut() {
            Some(adding) => &mut adding.target,
            None => &mut s.scratch,
        })
        .on_submit(|s: &mut App, _| actions::add_machine(s))
        .build(k)
        .key("target");
    let taken = |h: &String| s.machine(h).is_some();
    let hosts: Vec<El> = adding
        .suggestions
        .iter()
        .filter(|h| !taken(h))
        .map(|h| {
            let host = h.clone();
            Button::new(h.clone())
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut App| {
                    if let Some(adding) = s.adding.as_mut() {
                        adding.target = rune::TextEdit::new(host.clone());
                        adding.error = None;
                    }
                })
                .build(k)
                .key(format!("host/{h}"))
        })
        .collect();
    let mut body = col()
        .w_full()
        .padding(16.0)
        .pt(0.0)
        .gap(12.0)
        .child(meta(
            k,
            "The app runs `clanka rpc` there over SSH, without a password prompt: the machine \
             needs a key SSH can use on its own, and a clanka new enough to have `clanka rpc`.",
        ))
        .child(field);
    if let Some(error) = &adding.error {
        body = body.child(para(k, error.clone()).color(k.c.danger.fg).key("add-error"));
    }
    body = if hosts.is_empty() {
        body.child(meta(k, "No more Host names in ~/.ssh/config to suggest."))
    } else {
        body.child(meta(k, "From ~/.ssh/config:"))
            .child(row().w_full().gap(6.0).flex_wrap().children(hosts))
    };
    let close = |s: &mut App| s.adding = None;
    body = body.child(
        row()
            .w_full()
            .gap(8.0)
            .justify_end()
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .on_press(close)
                    .build(k)
                    .key("cancel-add"),
            )
            .child(
                Button::new("Add")
                    .variant(ButtonVariant::Contrast)
                    .disabled(adding.target.text.trim().is_empty())
                    .on_press(actions::add_machine)
                    .build(k)
                    .key("add"),
            ),
    );
    Dialog::new("adding", "Add a machine")
        .width(480.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(close)
        .child(body)
        .build(k, layer);
}
