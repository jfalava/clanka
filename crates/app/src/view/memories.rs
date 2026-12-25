//! The Memories tab: filters, the table, and the memory opened beside it
//! with its facts, what was said and its history. With the doctor on, ticks
//! for deleting and re-reading.

use super::parts::{level, mark, marks, meta, nothing, para, scroll, section};
use crate::actions;
use crate::state::{App, Asking, Open, REREAD_BATCH};
use crate::text;
use clanka_protocol::model::{Level, Memory, MemoryType, Status};
use jfalava_ui_rune::Tone;
use rune::{Align, El, col, row, text as label};
use rune_kit::{
    Button, ButtonVariant, Cell, Checkbox, ControlSize, IconButton, IconButtonVariant, Kit, Select,
    Spinner, Table, TableColumn, TextInput,
};
use std::borrow::Cow;

const EVERY_TYPE: &str = "Every type";
const EVERY_LEVEL: &str = "Every level";
const STATUSES: [(&str, Option<Status>); 3] = [
    ("Current", Some(Status::Active)),
    ("Replaced", Some(Status::Superseded)),
    ("Both", None),
];
const FACTS: [&str; 2] = ["Any facts", "Facts never said"];

fn menu(s: &App, key: &'static str) -> bool {
    s.menu == Some(key)
}

fn toggle(key: &'static str) -> impl Fn(&mut App) + Clone {
    move |s: &mut App| s.menu = if s.menu == Some(key) { None } else { Some(key) }
}

/// Changes a filter and works out the table again.
fn filter(s: &mut App, change: impl FnOnce(&mut crate::state::Filters)) {
    s.menu = None;
    if let Some(open) = s.open.as_mut() {
        change(&mut open.filters);
        open.refilter();
    }
}

fn filters(s: &App, open: &Open, k: &Kit, layer: &mut Vec<El>) -> El {
    let f = &open.filters;
    let kinds: Vec<String> = std::iter::once(EVERY_TYPE.to_owned())
        .chain(MemoryType::ALL.iter().map(|t| text::words(t.as_str())))
        .collect();
    let levels: Vec<&str> = std::iter::once(EVERY_LEVEL)
        .chain(Level::ALL.iter().map(|l| l.as_str()))
        .collect();
    let kind_now = f
        .kind
        .map_or(EVERY_TYPE.to_owned(), |t| text::words(t.as_str()));
    let level_now = f.level.map_or(EVERY_LEVEL, Level::as_str);
    let status_now = STATUSES
        .iter()
        .find(|(_, st)| *st == f.status)
        .map_or("Both", |(w, _)| *w);
    let statuses: Vec<&str> = STATUSES.iter().map(|(w, _)| *w).collect();
    let close = |s: &mut App| s.menu = None;
    let find = TextInput::new(&open.find)
        // What people type, in the brand's serif, as jfa.dev sets inputs.
        .text_style(super::parts::input(s, k))
        .label("Find")
        .placeholder("Words in a memory or its facts, or #12")
        .width(Some(250.0))
        .on_edit(|s: &mut App| match s.open.as_mut() {
            Some(open) => &mut open.find,
            None => &mut s.scratch,
        })
        .on_change(|s: &mut App, _| {
            if let Some(open) = s.open.as_mut() {
                open.refilter();
            }
        })
        .build(k)
        .key("find");
    row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .center_y()
        .child(find)
        .child(
            Select::new("kind", &kinds)
                .label("Type")
                .width(140.0)
                .current(Some(&kind_now))
                .open(menu(s, "kind"))
                .on_toggle(toggle("kind"))
                .on_close(close)
                .on_choose(|s: &mut App, v: &str, _| {
                    let kind = MemoryType::ALL
                        .iter()
                        .copied()
                        .find(|t| text::words(t.as_str()) == v);
                    filter(s, |f| f.kind = kind);
                })
                .build(k, layer),
        )
        .child(
            Select::new("level", &levels)
                .label("Level")
                .width(120.0)
                .current(Some(level_now))
                .open(menu(s, "level"))
                .on_toggle(toggle("level"))
                .on_close(close)
                .on_choose(|s: &mut App, v: &str, _| {
                    let level = Level::ALL.iter().copied().find(|l| l.as_str() == v);
                    filter(s, |f| f.level = level);
                })
                .build(k, layer),
        )
        .child(
            Select::new("status", &statuses)
                .label("Status")
                .width(110.0)
                .current(Some(status_now))
                .open(menu(s, "status"))
                .on_toggle(toggle("status"))
                .on_close(close)
                .on_choose(|s: &mut App, v: &str, _| {
                    let status = STATUSES
                        .iter()
                        .find(|(w, _)| *w == v)
                        .and_then(|(_, st)| *st);
                    filter(s, |f| f.status = status);
                })
                .build(k, layer),
        )
        .child(
            Select::new("facts", &FACTS)
                .label("Facts")
                .width(150.0)
                .current(Some(FACTS[usize::from(f.unsaid)]))
                .open(menu(s, "facts"))
                .on_toggle(toggle("facts"))
                .on_close(close)
                .on_choose(|s: &mut App, v: &str, _| {
                    let unsaid = v == FACTS[1];
                    filter(s, |f| f.unsaid = unsaid);
                })
                .build(k, layer),
        )
}

/// With the doctor on: what to do with the ticked memories.
fn ticked(open: &Open, k: &Kit) -> El {
    if open.ticked.is_empty() {
        return meta(k, "Tick memories to delete them or have them re-read.");
    }
    let chosen: Vec<i64> = open.ticked.iter().copied().collect();
    let eligible = open.rereadable().ids;
    let block = open.reread_block();
    let busy = open.repairing();
    let mut r = row()
        .key("ticked")
        .w_full()
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            label(format!("{} ticked", chosen.len()))
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        )
        .child(
            Button::new("Delete…")
                .variant(ButtonVariant::Danger)
                .disabled(busy)
                .on_press(move |s: &mut App| actions::ask_delete(s, chosen.clone()))
                .build(k)
                .key("ask-delete"),
        )
        .child(
            Button::new("Re-read…")
                .variant(ButtonVariant::Outline)
                .disabled(busy || block.is_some())
                .on_press(move |s: &mut App| {
                    actions::ask(
                        s,
                        Asking::Reread {
                            ids: eligible.clone(),
                        },
                    )
                })
                .build(k)
                .key("ask-reread"),
        )
        .child(
            Button::new("Clear")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut App| {
                    if let Some(open) = s.open.as_mut() {
                        open.ticked.clear();
                    }
                })
                .build(k)
                .key("clear-ticks"),
        );
    if let Some(block) = block {
        r = r.child(meta(k, block).grow(1.0).shrink().min_w(200.0));
    }
    r
}

fn shown_memory(s: &App, i: usize) -> Option<&Memory> {
    let open = s.open.as_ref()?;
    open.memories.value.as_ref()?.get(*open.shown.get(i)?)
}

fn table(s: &App, k: &Kit) -> El {
    let doctor = s.doctor_on();
    let kit = k.clone();
    let mut t = Table::new(
        |s: &App| &s.open.as_ref().expect(SHOWN).table,
        |s: &mut App| &mut s.open.as_mut().expect(SHOWN).table,
        |s: &App| s.open.as_ref().map_or(0, |o| o.shown.len()),
        |s: &App, i| Cow::Owned(shown_memory(s, i).map_or(String::new(), |m| m.id.to_string())),
    )
    .name("Memories");
    if doctor {
        t = t.column(
            TableColumn::new("tick", "")
                .label("Ticked")
                .width(36.0)
                .resizable(false),
        );
    }
    t = t.column(TableColumn::new("id", "#").width(56.0).align(Align::End));
    // With a memory open beside it the table is narrow: its type and date are
    // in the pane, and the text keeps the room.
    let narrow = s.open.as_ref().is_some_and(|o| o.opened.is_some());
    if !narrow {
        t = t.column(TableColumn::new("kind", "Type").width(110.0));
    }
    t = t.column(TableColumn::new("level", "Level").width(78.0));
    if !narrow {
        t = t.column(TableColumn::new("written", "Written").width(106.0));
    }
    t.column(TableColumn::new("memory", "Memory").flex(1.0).min(160.0))
        .cell(move |s: &App, i, column| {
            let Some(m) = shown_memory(s, i) else {
                return Cell::text("");
            };
            let replaced = m.status == Status::Superseded;
            let plain = |t: String| {
                if replaced {
                    Cell::text(t).muted()
                } else {
                    Cell::text(t)
                }
            };
            match column {
                "tick" => {
                    let id = m.id;
                    let on = s.open.as_ref().is_some_and(|o| o.ticked.contains(&id));
                    Cell::el(
                        Checkbox::new(on)
                            .label(format!("Tick memory #{id}"))
                            .hide_label()
                            .on_toggle(move |s: &mut App| {
                                if let Some(open) = s.open.as_mut()
                                    && !open.ticked.remove(&id)
                                {
                                    open.ticked.insert(id);
                                }
                            })
                            .build(&kit)
                            .key(format!("tick/{id}")),
                    )
                }
                "id" => Cell::text(format!("#{}", m.id)).mono().muted(),
                "kind" => plain(text::words(m.kind.as_str())),
                "level" => Cell::el(level(&kit, m.level).unwrap_or_else(rune::el)),
                "written" => plain(text::day(m.created_at)),
                _ => plain(m.interpretation.clone()),
            }
        })
        .on_select(|s: &mut App, id, _| {
            if let Ok(id) = id.parse() {
                actions::open_memory(s, id);
            }
        })
        .build(s, k)
        .grow(1.0)
        .min_h(0.0)
}

const SHOWN: &str = "the table is shown only for an open companion";

fn facts(open: &Open, m: &Memory, k: &Kit) -> El {
    let issues: Vec<_> = open
        .issues
        .value
        .iter()
        .flatten()
        .filter(|i| i.memory == m.id)
        .collect();
    if m.facts.is_empty() {
        return nothing(
            k,
            "No facts: nothing here can be checked against what was said.",
        );
    }
    let mut c = col().w_full().gap(6.0);
    for (name, value) in &m.facts {
        let unsaid = issues
            .iter()
            .any(|i| i.fact.as_ref().is_some_and(|(n, _)| n == name));
        let mut r = row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(label(name.clone()).font(k.ty.small).color(k.c.text_muted))
            .child(para(k, text::fact(value)).grow(1.0).shrink());
        if unsaid {
            r = r.child(mark(k, "never said", Tone::Danger));
        }
        c = c.child(r);
    }
    if issues.iter().any(|i| i.fact.is_none()) {
        c = c.child(
            meta(k, "It has facts and cites no turns to check them against.").color(k.c.danger.fg),
        );
    }
    c
}

fn about(open: &Open, m: &Memory, k: &Kit) -> El {
    let mut lines = vec![if m.updated_at != m.created_at {
        format!(
            "Written {}, changed {}",
            text::when(m.created_at),
            text::when(m.updated_at)
        )
    } else {
        format!("Written {}", text::when(m.created_at))
    }];
    if let Some(at) = m.occurred_at {
        lines.push(format!("About {}", text::day(at)));
    }
    lines.push(format!(
        "Recalled {}",
        text::plural(m.recall_count as usize, "time", "times")
    ));
    if let Some(strength) = m.strength {
        lines.push(format!("Held with strength {strength:.2}"));
    }
    if let Some(v) = m.valence {
        lines.push(format!("Feels {}", text::signed(v)));
    }
    if let Some(at) = m.resolved_at {
        lines.push(format!("Closed {}", text::when(at)));
    }
    if let Some(by) = m.superseded_by {
        lines.push(format!("Replaced by #{by}"));
    }
    for other in open
        .memories
        .value
        .iter()
        .flatten()
        .filter(|o| o.superseded_by == Some(m.id))
    {
        lines.push(format!("Replaced #{}", other.id));
    }
    lines.push(format!(
        "Persona {}",
        &m.persona_hash[..m.persona_hash.len().min(8)]
    ));
    col()
        .w_full()
        .gap(2.0)
        .children(lines.into_iter().map(|l| meta(k, l)))
}

fn said(open: &Open, k: &Kit) -> El {
    if let Some(error) = &open.detail.error {
        return nothing(
            k,
            format!("This memory's history could not be read: {error}"),
        );
    }
    let Some(detail) = &open.detail.value else {
        return row()
            .gap(8.0)
            .center_y()
            .child(Spinner::new().build(k))
            .child(meta(k, "Reading…"));
    };
    let turns = if detail.turns.is_empty() {
        nothing(k, "It cites no turns: it was not written from an exchange.")
    } else {
        col()
            .w_full()
            .gap(8.0)
            .children(detail.turns.iter().map(|t| {
                let who = match t.speaker.as_str() {
                    "user" => "You",
                    "companion" => "Companion",
                    peer => peer,
                };
                let echo = match (t.echo, t.hidden) {
                    (true, true) => " · echo · rewound out of character",
                    (true, false) => " · echo",
                    (false, true) => " · rewound out of character",
                    (false, false) => "",
                };
                let fill = if t.speaker == "user" {
                    k.c.layer_02
                } else {
                    k.c.layer_01
                };
                col()
                    .w_full()
                    .gap(4.0)
                    .padding(8.0)
                    .radius(k.radius.md)
                    .fill(fill)
                    .border(1.0, k.c.border_weak)
                    .child(meta(
                        k,
                        format!("{who} · {}{echo}", text::when(t.created_at)),
                    ))
                    .child(para(k, t.content.clone()))
            }))
    };
    let history = col()
        .w_full()
        .gap(10.0)
        .children(detail.versions.iter().rev().map(|v| {
            let mut head = row()
                .w_full()
                .gap(6.0)
                .center_y()
                .flex_wrap()
                .child(meta(k, text::when(v.created_at)).w(130.0))
                .child(mark(k, &v.reason, Tone::Neutral))
                .children(level(k, v.level));
            if let Some(drift) = v.drift_magnitude {
                head = head.child(meta(k, format!("drift {drift:.2}")).w(80.0));
            }
            col()
                .w_full()
                .gap(4.0)
                .pl(10.0)
                .border(1.0, k.c.border_weak)
                .padding(8.0)
                .radius(k.radius.sm)
                .child(head)
                .child(para(k, v.interpretation.clone()))
        }));
    col()
        .w_full()
        .gap(16.0)
        .child(section(k, "What was said", turns))
        .child(section(k, "History", history))
}

fn opened(s: &App, open: &Open, m: &Memory, k: &Kit) -> El {
    let unsaid = open.unsaid().contains(&m.id);
    let mut body = col()
        .w_full()
        .gap(16.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    label(format!("#{}", m.id))
                        .font(k.ty.ui_medium.mono())
                        .color(k.c.text_base),
                )
                .child(
                    label(text::words(m.kind.as_str()))
                        .font(k.ty.ui)
                        .color(k.c.text_muted),
                )
                .children(level(k, m.level))
                .child(rune::el().grow(1.0))
                .child(
                    IconButton::new(k.glyph.close)
                        .variant(IconButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .label("Close the memory")
                        .on_press(actions::close_memory)
                        .build(k)
                        .key("close-memory"),
                ),
        )
        .child(para(k, m.interpretation.clone()))
        .child(marks(k, m, unsaid))
        .child(section(k, "Facts", facts(open, m, k)))
        .child(section(k, "About it", about(open, m, k)))
        .child(said(open, k));
    if s.doctor_on() {
        let id = m.id;
        body = body.child(
            row().child(
                Button::new("Delete this memory…")
                    .variant(ButtonVariant::Danger)
                    .disabled(open.repairing())
                    .on_press(move |s: &mut App| actions::ask_delete(s, vec![id]))
                    .build(k)
                    .key("delete-one"),
            ),
        );
    }
    col()
        .key("opened")
        .w(380.0)
        .h_full()
        .min_h(0.0)
        .border(1.0, k.c.border_weak)
        .radius(k.radius.md)
        .child(scroll("opened-scroll", body.padding(12.0)))
}

pub fn tab(s: &App, open: &Open, k: &Kit, layer: &mut Vec<El>) -> El {
    let Some(all) = &open.memories.value else {
        let body = match &open.memories.error {
            Some(error) => nothing(k, format!("The memories could not be read: {error}")),
            None => row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().build(k))
                .child(meta(k, "Reading…")),
        };
        return col().w_full().child(body);
    };
    let mut c = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .child(filters(s, open, k, layer));
    if s.doctor_on() {
        c = c.child(ticked(open, k));
    }
    let listing = if open.shown.is_empty() {
        col().w_full().grow(1.0).child(nothing(
            k,
            if all.is_empty() {
                "This companion remembers nothing yet."
            } else {
                "No memory matches these filters."
            },
        ))
    } else {
        col()
            .key("memories-frame")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .radius(k.radius.md)
            .border(1.0, k.c.border_weak)
            .clip_rounded(k.radius.md)
            .child(table(s, k))
    };
    let mut middle = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(listing.grow(1.0).shrink().min_w(0.0));
    if let Some(m) = open.opened.and_then(|id| open.memory(id)) {
        middle = middle.child(opened(s, open, m, k));
    }
    let count = format!(
        "{} of {} shown.{}",
        open.shown.len(),
        text::plural(all.len(), "memory", "memories"),
        if s.doctor_on() && !open.ticked.is_empty() {
            format!(" At most {REREAD_BATCH} are re-read at a time.")
        } else {
            String::new()
        }
    );
    c.child(middle).child(meta(k, count).pb(12.0))
}
