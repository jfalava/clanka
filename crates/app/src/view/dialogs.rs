//! The question asked before a repair, with the core's own plan for a delete
//! or a rollback, and the dialog that adds a machine.

use super::parts::{meta, notice, para, said};
use crate::actions;
use crate::state::{App, Asking, Chores, Data, LoreAsking, MAX_ROUNDS, Open, Period};
use crate::text;
use clanka_protocol::model::{Chore, Level, Memory, TidyStep};
use jfalava_ui_rune::{Callout, Tone};
use rune::{El, col, row, text as label};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, Spinner, TextArea, TextInput};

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
            .child(said(
                k,
                Tone::Danger,
                format!("What this would do could not be worked out, so it cannot run: {error}"),
            ))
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

fn question(s: &App, open: &Open, k: &Kit) -> Option<Question> {
    // Asked of a companion that does not open, so before its overview is needed.
    if let Some(Asking::Reembed) = &open.asking {
        return Some(reembed(s, open, k));
    }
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
                    .children(text::still_held(&d.snapshots).map(|t| para(k, t)))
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
                            .children(ids_line(k, "Reopened or hot again", &r.reopened))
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
        Asking::Continue => Question {
            title: format!("Continue {} under its new persona?", o.name),
            description: "Every memory stays as it was felt under the old persona; what it \
                          writes from now on is written under the new one. Instant, and no \
                          model is asked."
                .into(),
            body: Vec::new(),
            action: "Continue".into(),
            danger: false,
        },
        Asking::Update => {
            let model = o.model.clone().unwrap_or_else(|| "The model".into());
            Question {
                title: format!("Have {model} re-read {}'s memories?", o.name),
                description: format!(
                    "The new persona is accepted and the memory frozen while {model} re-reads \
                     every memory that cites what was said, a batch at a time, from the \
                     transcript. Seared memories never change, and the old text stays in each \
                     memory's history. It unfreezes when done, unless it was frozen before. If \
                     it stops partway, it stays frozen and Update can run again. Cancel stops \
                     it only before the first batch."
                ),
                body: Vec::new(),
                action: "Update".into(),
                danger: false,
            }
        }
        Asking::Fork { typed } => {
            let field = TextInput::new(typed)
                .label(format!("Type {} to fork", open.name))
                .placeholder(open.name.clone())
                .width(None)
                .on_edit(
                    |s: &mut App| match s.open.as_mut().and_then(|o| o.asking.as_mut()) {
                        Some(Asking::Fork { typed }) => typed,
                        _ => &mut s.scratch,
                    },
                )
                .on_submit(|s: &mut App, _| actions::confirm(s))
                .build(k)
                .key("typed-name");
            Question {
                title: format!("Start over from {}'s soul.md?", open.name),
                description: format!(
                    "{}'s memory is archived: kept, and read-only for good. The soul.md gets a \
                     new ID and a new database key, so the next conversation starts a companion \
                     with no memories, under the soul.md as it is now. There is no undo.",
                    open.name
                ),
                body: vec![
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(para(k, format!("Type {} to fork", open.name)))
                        .child(field),
                ],
                action: "Fork".into(),
                danger: true,
            }
        }
        Asking::Forget { note } => {
            let mut body = vec![
                Callout::new(Tone::Neutral)
                    .build(k)
                    .child(para(k, note.text.clone())),
            ];
            if let Some(line) = &note.released {
                body.push(
                    Callout::new(Tone::Warning)
                        .child(said(
                            k,
                            Tone::Warning,
                            format!(
                                "It was released into {}'s ledger as line [{}], and that line \
                                 stays. Strike it on the machine's Lore page too.",
                                note.entry,
                                text::short_id(line)
                            ),
                        ))
                        .build(k),
                );
            }
            Question {
                title: format!("Forget note {} on {}?", note.id, note.entry),
                description: format!(
                    "{} no longer knows it. There is no undo: a note goes only this way.",
                    o.name
                ),
                body,
                action: "Forget".into(),
                danger: true,
            }
        }
        Asking::Reembed => reembed(s, open, k),
        Asking::Restore {
            snapshot,
            plan: p,
            typed,
        } => {
            let at = text::utc(snapshot.taken_at);
            let field = TextInput::new(typed)
                .label(format!("Type {} to restore", o.name))
                .placeholder(o.name.clone())
                .width(None)
                .on_edit(
                    |s: &mut App| match s.open.as_mut().and_then(|o| o.asking.as_mut()) {
                        Some(Asking::Restore { typed, .. }) => typed,
                        _ => &mut s.scratch,
                    },
                )
                .on_submit(|s: &mut App, _| actions::confirm(s))
                .build(k)
                .key("typed-name");
            let mut body = vec![plan(k, p, |r| {
                Callout::new(Tone::Neutral).build(k).child(para(
                    k,
                    format!(
                        "{}, {} and {} since then go.",
                        memories(r.memories),
                        text::plural(r.turns, "turn", "turns"),
                        text::plural(r.writes, "write", "writes")
                    ),
                ))
            })];
            let gateway = if s.machine(&open.key.machine).is_some_and(|m| m.hermes()) {
                " Restart Hermes' gateway… is offered once it is done."
            } else {
                ""
            };
            body.push(
                Callout::new(Tone::Warning)
                    .child(said(
                        k,
                        Tone::Warning,
                        format!(
                            "A Hermes gateway, `clanka chat` and an MCP server that have {} open \
                             answer nothing from it until they are started again.{gateway}",
                            o.name
                        ),
                    ))
                    .build(k),
            );
            if !o.frozen {
                body.push(
                    Callout::new(Tone::Danger)
                        .child(said(
                            k,
                            Tone::Danger,
                            "Freeze it first: a restore works only while nothing writes.",
                        ))
                        .build(k)
                        .key("restore-unfrozen"),
                );
            }
            body.push(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(para(k, format!("Type {} to restore", o.name)))
                    .child(field),
            );
            Question {
                title: format!("Restore {} to {at} UTC?", o.name),
                description: "Everything written since goes: memories, the transcript, the mood \
                              and every repair. A snapshot of now is taken first, so a restore \
                              can be undone. The soul.md is not part of a snapshot, and stays \
                              as it is. It stays frozen afterwards."
                    .into(),
                body,
                action: "Restore".into(),
                danger: true,
            }
        }
        Asking::RemoveSnapshot { snapshot } => Question {
            title: format!(
                "Delete the snapshot of {} UTC?",
                text::utc(snapshot.taken_at)
            ),
            description: "It is gone for good. The memory as it is now is not touched.".into(),
            body: Vec::new(),
            action: "Delete".into(),
            danger: true,
        },
        Asking::StrikeBy {
            period, plan: p, ..
        } => {
            let when = match period {
                Period::Everything => "ever".to_owned(),
                p => format!("in the {}", p.label().to_lowercase()),
            };
            let name = o.name.clone();
            Question {
                title: format!("Strike what {} added to the lore?", o.name),
                description: format!(
                    "Every line {} added {when}, in every entry, is hidden from every reader. \
                     Each stays in its ledger with your strike after it.",
                    o.name
                ),
                body: vec![plan(k, p, |plan| {
                    Callout::new(Tone::Neutral).build(k).child(para(
                        k,
                        match plan.struck {
                            0 => format!("{name} added no lines {when}: nothing to strike."),
                            n => format!("{} would be struck.", text::plural(n, "line", "lines")),
                        },
                    ))
                })],
                action: match p.value {
                    Some(plan) if plan.struck > 0 => {
                        format!("Strike {}", text::plural(plan.struck, "line", "lines"))
                    }
                    _ => "Strike".into(),
                },
                danger: true,
            }
        }
    })
}

/// Rebuild vectors…, which downloads the model first when it is not all there.
fn reembed(s: &App, open: &Open, k: &Kit) -> Question {
    let machine = s.machine(&open.key.machine);
    let downloads = machine.and_then(|m| m.rebuild_downloads());
    // The plan is the model's state, read again when the question was asked;
    // a read that failed leaves the plain rebuild.
    let body = match (machine, downloads) {
        (Some(m), None) => plan(k, &m.model, |_| rune::el()),
        (Some(m), Some(true)) => {
            let model = m.model.value.as_ref().expect("missing files were read");
            let missing = model.missing.len();
            Callout::new(Tone::Neutral).build(k).key("plan").child(para(
                k,
                format!(
                    "With {}, the model config.toml names. {} of its files {} not on {}: they \
                     are downloaded first.",
                    model.model,
                    missing,
                    if missing == 1 { "is" } else { "are" },
                    open.key.machine
                ),
            ))
        }
        (Some(m), Some(false)) => match &m.model.value {
            Some(model) if m.model.error.is_none() => {
                Callout::new(Tone::Neutral).build(k).key("plan").child(para(
                    k,
                    format!("With {}, the model config.toml names.", model.model),
                ))
            }
            _ => rune::el(),
        },
        (None, _) => rune::el(),
    };
    // In the body, not the description, which is plain text: `clanka chat`
    // is shown in mono there.
    let others = notice(
        k,
        Tone::Warning,
        format!(
            "When the model changes, a Hermes gateway, `clanka chat` and an MCP server that have \
             {} open fail their turns until they are started again.{}",
            open.name,
            if machine.is_some_and(|m| m.hermes()) {
                " Restart Hermes' gateway… is offered once it is done."
            } else {
                ""
            }
        ),
    );
    Question {
        title: format!("Rebuild {}'s vectors?", open.name),
        description: "Every memory is embedded again, and the vectors are replaced all at once, \
                      or not at all if it stops."
            .into(),
        body: vec![body, others],
        action: if downloads == Some(true) {
            "Download the model and rebuild".into()
        } else {
            "Rebuild".into()
        },
        danger: false,
    }
}

/// How many of a button's chores its question lists.
const LISTED: usize = 12;

/// The Tidy page's question before one of its buttons: what the report on
/// screen says it will do.
pub fn tidy_confirm(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !matches!(s.selected, Some(crate::state::Selected::Tidy(_))) {
        return;
    }
    let Some(page) = &s.tidy else {
        return;
    };
    let (Some(chores), Some(report)) = (page.asking, page.report.value.as_ref()) else {
        return;
    };
    let lines = chores.in_report(report);
    let mut list = Callout::new(Tone::Neutral)
        .build(k)
        .key("tidy-plan")
        .children(lines.iter().take(LISTED).map(|l| para(k, l.clone())));
    if lines.len() > LISTED {
        list = list.child(meta(k, format!("and {} more.", lines.len() - LISTED)));
    }
    let mut body = vec![list];
    let rebuilds = chores == Chores::Apply
        && report.sections.iter().flat_map(|s| &s.chores).any(|c| {
            matches!(
                c,
                Chore::StaleVectors
                    | Chore::Skipped {
                        step: TidyStep::Rebuilding,
                        ..
                    }
            )
        });
    if rebuilds {
        body.push(
            Callout::new(Tone::Warning)
                .child(said(
                    k,
                    Tone::Warning,
                    "Anything that has a rebuilt companion open, such as a Hermes gateway or an \
                     MCP server, fails its turns until it is restarted. Restart Hermes' \
                     gateway… is offered afterwards where the plugin is installed.",
                ))
                .build(k),
        );
    }
    if rebuilds || chores == Chores::Sleep {
        body.push(
            Callout::new(Tone::Neutral)
                .child(said(
                    k,
                    Tone::Neutral,
                    "A snapshot of each companion is taken first, before its vectors are \
                     rebuilt or its nights slept on: its Doctor tab goes back to it.",
                ))
                .build(k)
                .key("tidy-snapshots"),
        );
    }
    let stops = "Cancel stops it between two chores; the ones done stay done.";
    let q = match chores {
        Chores::Apply => Question {
            title: "Do the chores?".into(),
            description: format!(
                "On {}: what the report lists, and anything like it that tidy finds when it \
                 runs, since it looks again first. {stops}",
                page.machine
            ),
            body,
            action: "Do the chores".into(),
            danger: false,
        },
        Chores::Sleep => Question {
            title: "Sleep on the nights left?".into(),
            description: format!(
                "Each companion sleeps on its nights with its own model, as after a \
                 conversation: these are model calls, and they write memories. {stops}"
            ),
            body,
            action: "Sleep".into(),
            danger: false,
        },
        Chores::Strike => Question {
            title: "Strike the repeats?".into(),
            description: "No companion reads a struck line again; each stays in its ledger \
                          with your strike after it. A repeat written after this report is \
                          struck too: it copies a line that stays."
                .into(),
            body,
            action: format!("Strike {}", text::plural(lines.len(), "line", "lines")),
            danger: true,
        },
    };
    ask_dialog(
        k,
        layer,
        q,
        page.offers(chores),
        actions::dismiss_chores,
        actions::confirm_chores,
    );
}

/// Restart Hermes' gateway…: asks first, then says what it restarted.
pub fn gateway(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(g) = &s.gateway else {
        return;
    };
    let running = g.done.loading.is_some();
    let (body, actions_row) = match (&g.done.value, &g.done.error) {
        (Some(done), _) => (
            para(k, format!("Restarted {}.", done.restarted.join(" and "))),
            vec![
                Button::new("Close")
                    .on_press(actions::close_gateway)
                    .build(k)
                    .key("gateway-close"),
            ],
        ),
        (None, error) => {
            let mut c = col().w_full().gap(8.0);
            if let Some(why) = error {
                c = c.child(
                    Callout::new(Tone::Danger)
                        .child(said(
                            k,
                            Tone::Danger,
                            format!("It was not restarted: {why}"),
                        ))
                        .build(k),
                );
            }
            if running {
                c = c.child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(Spinner::new().size(12.0).build(k))
                        .child(meta(k, "Restarting…")),
                );
            }
            (
                c,
                vec![
                    Button::new("Cancel")
                        .variant(ButtonVariant::Ghost)
                        .disabled(running)
                        .on_press(actions::close_gateway)
                        .build(k)
                        .key("gateway-cancel"),
                    Button::new("Restart")
                        .variant(ButtonVariant::Danger)
                        .disabled(running || error.is_some())
                        .on_press(actions::confirm_gateway)
                        .build(k)
                        .key("gateway-restart"),
                ],
            )
        }
    };
    Dialog::new(
        "gateway",
        format!("Restart Hermes' gateway on {}?", g.machine),
    )
    .description(
        "Every Hermes conversation on that machine is cut, for every companion there, \
             live ones included, and the gateway opens each companion again from what is on \
             disk now.",
    )
    .width(520.0)
    .fit()
    .open(true)
    .close_button(false)
    .on_close(actions::close_gateway)
    .child(
        col()
            .w_full()
            .padding(16.0)
            .pt(0.0)
            .gap(12.0)
            .child(body)
            .child(row().w_full().gap(8.0).justify_end().children(actions_row)),
    )
    .build(k, layer);
}

/// `clanka soul guide`, to read beside the soul.md.
pub fn guide(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(guide) = &s.guide else {
        return;
    };
    let body = match (&guide.value, &guide.error) {
        (_, Some(error)) => para(k, format!("The guide could not be read: {error}")),
        (Some(text), None) => {
            let mut c = col().w_full().gap(10.0);
            for block in text.split("\n\n") {
                let block = block.trim();
                c = c.child(match block.strip_prefix('#') {
                    Some(heading) => {
                        super::parts::heading(k, heading.trim_start_matches('#').trim())
                    }
                    None if block.starts_with("```") || block.starts_with("    ") => {
                        jfalava_ui_rune::code(k, block.trim_matches('`').trim())
                    }
                    None => para(k, block.to_owned()),
                });
            }
            c
        }
        (None, None) => row()
            .gap(8.0)
            .center_y()
            .child(Spinner::new().size(12.0).build(k))
            .child(meta(k, "Reading…")),
    };
    let close = |s: &mut App| s.guide = None;
    Dialog::new("guide", "Writing a soul")
        .width(640.0)
        .open(true)
        .close_button(false)
        .on_close(close)
        .child(
            col()
                .w_full()
                .h_full()
                .min_h(0.0)
                .padding(16.0)
                .pt(0.0)
                .gap(12.0)
                .child(super::parts::scroll("guide-text", body))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(super::parts::docs(k, "/souls/writing-a-persona/").key("guide-docs"))
                        .child(rune::el().grow(1.0))
                        .child(
                            Button::new("Close")
                                .on_press(close)
                                .build(k)
                                .key("guide-close"),
                        ),
                ),
        )
        .build(k, layer);
}

pub fn confirm(s: &App, k: &Kit, layer: &mut Vec<El>) {
    // A question is asked over the page it belongs to.
    if !matches!(s.selected, Some(crate::state::Selected::Companion(_))) {
        return;
    }
    let Some(open) = &s.open else {
        return;
    };
    let Some(q) = question(s, open, k) else {
        return;
    };
    ask_dialog(
        k,
        layer,
        q,
        s.confirmable(),
        actions::dismiss,
        actions::confirm,
    );
}

fn ask_dialog(
    k: &Kit,
    layer: &mut Vec<El>,
    q: Question,
    confirmable: bool,
    dismiss: fn(&mut App),
    confirm: fn(&mut App),
) {
    let actions_row = row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_press(dismiss)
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
                .disabled(!confirmable)
                .on_press(confirm)
                .build(k)
                .key("confirm"),
        );
    Dialog::new("ask", q.title)
        .description(q.description)
        .width(520.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(dismiss)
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

/// The Lore page's question before a change.
pub fn lore_confirm(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !matches!(s.selected, Some(crate::state::Selected::Lore(_))) {
        return;
    }
    let Some(page) = &s.lore else {
        return;
    };
    let q = match page.asking.as_ref() {
        None => return,
        Some(LoreAsking::Strike { entry, line }) => Question {
            title: format!("Strike this line from {entry}?"),
            description: "No companion reads it again. It stays in the ledger with your strike \
                          after it, and git keeps the change on record where the lore is a \
                          repository."
                .into(),
            body: vec![
                Callout::new(Tone::Neutral)
                    .build(k)
                    .child(meta(k, super::lore::byline(line)))
                    .child(para(k, line.text.clone())),
            ],
            action: "Strike".into(),
            danger: true,
        },
        Some(LoreAsking::New { id, title }) => {
            let id_field = TextInput::new(id)
                .label("ID")
                .placeholder("ashford/manor")
                .width(None)
                .on_edit(
                    |s: &mut App| match s.lore.as_mut().and_then(|p| p.asking.as_mut()) {
                        Some(LoreAsking::New { id, .. }) => id,
                        _ => &mut s.scratch,
                    },
                )
                .on_submit(|s: &mut App, _| actions::confirm_lore(s))
                .build(k)
                .key("new-id");
            let title_field = TextInput::new(title)
                .label("Title")
                .placeholder("The ID's last word, unless you give one")
                .width(None)
                .on_edit(
                    |s: &mut App| match s.lore.as_mut().and_then(|p| p.asking.as_mut()) {
                        Some(LoreAsking::New { title, .. }) => title,
                        _ => &mut s.scratch,
                    },
                )
                .on_submit(|s: &mut App, _| actions::confirm_lore(s))
                .build(k)
                .key("new-title");
            Question {
                title: "New lore entry".into(),
                description: "An entry is a file in the lore, named by its ID: lowercase words \
                              joined by -, with / for a directory. Edit… on it writes its text."
                    .into(),
                body: vec![
                    col().w_full().gap(6.0).child(para(k, "ID")).child(id_field),
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(para(k, "Title"))
                        .child(title_field),
                ],
                action: "Create".into(),
                danger: false,
            }
        }
        Some(LoreAsking::Redigest { entry, companion }) => {
            let choices = super::lore::opened_companions(s);
            let body =
                if choices.is_empty() {
                    para(
                        k,
                        format!(
                            "No companion on {} has been opened, so none has a model to run it.",
                            page.machine
                        ),
                    )
                } else {
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(meta(k, "On whose model:"))
                        .child(row().w_full().gap(6.0).flex_wrap().children(
                            choices.into_iter().map(|(id, name)| {
                                Button::new(name)
                                    .variant(if *companion == Some(id) {
                                        ButtonVariant::Contrast
                                    } else {
                                        ButtonVariant::Outline
                                    })
                                    .on_press(move |s: &mut App| {
                                        if let Some(LoreAsking::Redigest { companion, .. }) =
                                            s.lore.as_mut().and_then(|p| p.asking.as_mut())
                                        {
                                            *companion = Some(id);
                                        }
                                    })
                                    .build(k)
                                    .key(format!("redigest-on/{id}"))
                            }),
                        ))
                };
            Question {
                title: format!("Write a new digest of {entry}?"),
                description: "The model folds the entry's lines into one digest, in no \
                              companion's voice, checked as the keeper's is: every name and \
                              number in it must be in the entry or a line it cites."
                    .into(),
                body: vec![body],
                action: "Redigest".into(),
                danger: false,
            }
        }
    };
    ask_dialog(
        k,
        layer,
        q,
        page.confirmable(),
        actions::dismiss_lore,
        actions::confirm_lore,
    );
}

/// Draft: a new companion on a machine, written by its model from a brief.
pub fn draft(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(d) = &s.drafting else {
        return;
    };
    let running = d.running.is_some();
    let name = TextInput::new(&d.name)
        .label("Name")
        .placeholder("Mara")
        .width(None)
        .on_edit(|s: &mut App| match s.drafting.as_mut() {
            Some(d) => &mut d.name,
            None => &mut s.scratch,
        })
        .build(k)
        .key("draft-name");
    let brief = TextArea::new(&d.brief)
        .label("Brief")
        .placeholder(
            "Who they are, in a sentence or a paragraph: age, look, situation, how they talk.",
        )
        .width(None)
        .rows(5)
        .on_edit(|s: &mut App| match s.drafting.as_mut() {
            Some(d) => &mut d.brief,
            None => &mut s.scratch,
        })
        .build(k)
        .key("draft-brief");
    let rounds = row()
        .gap(6.0)
        .center_y()
        .children((0..=MAX_ROUNDS).map(|n| {
            Button::new(n.to_string())
                .variant(if d.rounds == n {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::Outline
                })
                .disabled(running)
                .on_press(move |s: &mut App| actions::set_rounds(s, n))
                .build(k)
                .key(format!("rounds/{n}"))
        }));
    let mut body = col()
        .w_full()
        .padding(16.0)
        .pt(0.0)
        .gap(12.0)
        .child(col().w_full().gap(6.0).child(para(k, "Name")).child(name))
        .child(col().w_full().gap(6.0).child(para(k, "Brief")).child(brief))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(para(k, "Rewrites"))
                .child(rounds)
                .child(meta(
                    k,
                    "Most times the lint's warnings go back to the model for another try.",
                )),
        );
    if running {
        let progress = s
            .machine(&d.machine)
            .and_then(|m| m.client.as_ref())
            .and_then(|c| {
                c.all_pending()
                    .find(|(id, _)| Some(*id) == d.running)
                    .and_then(|(_, p)| Some(p.progress.as_ref()?.message.clone()))
            })
            .unwrap_or_else(|| "Asking the model…".into());
        body = body.child(
            Callout::new(Tone::Neutral)
                .build(k)
                .key("draft-progress")
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(Spinner::new().size(12.0).build(k))
                        .child(meta(k, progress)),
                ),
        );
    }
    if let Some(error) = &d.error {
        body = body.child(
            Callout::new(Tone::Danger)
                .child(said(
                    k,
                    Tone::Danger,
                    format!("No companion was made: {error}"),
                ))
                .build(k)
                .key("draft-error"),
        );
    }
    body = body.child(
        row()
            .w_full()
            .gap(8.0)
            .justify_end()
            .child(
                Button::new(if running { "Stop" } else { "Cancel" })
                    .variant(ButtonVariant::Ghost)
                    .on_press(actions::cancel_draft)
                    .build(k)
                    .key("cancel-draft"),
            )
            .child(
                Button::new("Draft")
                    .variant(ButtonVariant::Contrast)
                    .disabled(!d.ready())
                    .on_press(actions::draft)
                    .build(k)
                    .key("start-draft"),
            ),
    );
    Dialog::new("drafting", format!("Draft a companion on {}", d.machine))
        .description(
            "The machine's model writes a soul.md from your brief and the guide, and the lint's \
             warnings go back to it. Nothing is made until the last round is in. It is a draft: \
             read the persona before anyone talks to it.",
        )
        .width(560.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(|s: &mut App| {
            if s.drafting.as_ref().is_some_and(|d| d.running.is_none()) {
                s.drafting = None;
            }
        })
        .child(body)
        .build(k, layer);
}

/// The Add a machine dialog, over Settings' Machines.
pub fn add_machine(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(adding) = s.adding.as_ref() else {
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
