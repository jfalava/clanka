//! The Overview tab: counts, mood and note, open threads, the soul sections
//! the companion writes itself with their earlier versions, and memories by
//! type and level.

use super::parts::{mark, nothing, para, scroll, section};
use crate::actions;
use crate::state::{App, Open, Tab};
use crate::text;
use clanka_protocol::model::{Level, Memory, MemoryType, Section, Status, Urgency};
use jfalava_ui_rune::{Callout, Tone, meta};
use rune::{El, col, row, text as label};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Spinner};

fn stat(k: &Kit, title: &str, value: usize, danger: bool) -> El {
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .padding(12.0)
        .gap(4.0)
        .radius(k.radius.md)
        .border(1.0, k.c.border_weak)
        .fill(k.c.layer_01)
        .child(jfalava_ui_rune::label(k, title))
        .child(
            label(value.to_string())
                .font(k.ty.body_medium.mono())
                .color(if danger && value > 0 {
                    k.c.danger.fg
                } else {
                    k.c.text_base
                }),
        )
}

fn active(memories: &[Memory]) -> impl Iterator<Item = &Memory> {
    memories.iter().filter(|m| m.status == Status::Active)
}

fn stats(open: &Open, memories: &[Memory], k: &Kit) -> El {
    let current = active(memories).count();
    let threads = active(memories).filter(|m| m.is_open_thread()).count();
    let seared = active(memories)
        .filter(|m| m.level == Level::Seared)
        .count();
    row()
        .w_full()
        .gap(10.0)
        .child(stat(k, "Memories", current, false))
        .child(stat(k, "Replaced", memories.len() - current, false))
        .child(stat(k, "Open threads", threads, false))
        .child(stat(k, "Seared", seared, false))
        .child(stat(k, "Facts never said", open.unsaid().len(), true))
}

fn mood(open: &Open, k: &Kit) -> El {
    let Some(o) = &open.overview.value else {
        return nothing(k, "Reading…");
    };
    let Some(m) = &o.mood else {
        return nothing(k, "Not set yet.");
    };
    let dial = |name: &str, v: f64| {
        col()
            .grow(1.0)
            .gap(2.0)
            .child(jfalava_ui_rune::label(k, name))
            .child(
                label(text::signed(v))
                    .font(k.ty.body_medium.mono())
                    .color(k.c.text_base),
            )
    };
    let mut c = Callout::new(Tone::Neutral)
        .build(k)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(dial("Valence", m.valence))
                .child(dial("Energy", m.energy))
                .child(dial("Warmth", m.warmth)),
        )
        .child(para(k, m.cause.clone()));
    if let Some(note) = &o.note {
        c = c.child(meta(k, format!("Note for the next reply: {note}")));
    }
    c
}

fn thread_row(k: &Kit, m: &Memory) -> El {
    let id = m.id;
    let hot = m.urgency == Some(Urgency::Hot);
    row()
        .w_full()
        .gap(10.0)
        .items_start()
        .child(
            Button::new(format!("#{id}"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut App| {
                    actions::show_tab(s, Tab::Memories);
                    actions::open_memory(s, id);
                })
                .build(k)
                .key(format!("thread/{id}")),
        )
        .child(mark(
            k,
            m.urgency.map_or("open", |u| u.as_str()),
            if hot { Tone::Danger } else { Tone::Neutral },
        ))
        .child(para(k, m.interpretation.clone()).grow(1.0).shrink())
}

fn threads(memories: &[Memory], k: &Kit) -> El {
    let mut open: Vec<&Memory> = active(memories).filter(|m| m.is_open_thread()).collect();
    open.sort_by_key(|m| std::cmp::Reverse(m.id));
    if open.is_empty() {
        return nothing(k, "Nothing it is waiting to hear about.");
    }
    Callout::new(Tone::Neutral)
        .build(k)
        .children(open.into_iter().map(|m| thread_row(k, m)))
}

fn soul_section(open: &Open, name: Section, k: &Kit) -> El {
    let title = match name {
        Section::AboutUser => "About you",
        Section::Relationship => "The relationship",
    };
    let versions = open
        .overview
        .value
        .iter()
        .flat_map(|o| &o.sections)
        .find(|s| s.name == name)
        .map_or(&[][..], |s| &s.versions[..]);
    let content = match versions.split_last() {
        Some((now, earlier)) if !now.content.trim().is_empty() => {
            let mut c = Callout::new(Tone::Neutral)
                .build(k)
                .child(para(k, now.content.clone()))
                .child(meta(k, format!("Written {}", text::when(now.created_at))));
            if !earlier.is_empty() {
                let unfolded = open.earlier.contains(&name);
                let word = text::plural(earlier.len(), "earlier version", "earlier versions");
                c = c.child(
                    Button::new(if unfolded {
                        format!("Hide {word}")
                    } else {
                        format!("Show {word}")
                    })
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(move |s: &mut App| {
                        if let Some(open) = s.open.as_mut()
                            && !open.earlier.remove(&name)
                        {
                            open.earlier.insert(name);
                        }
                    })
                    .build(k)
                    .key(format!("earlier/{}", name.as_str())),
                );
                if unfolded {
                    c = c.children(earlier.iter().rev().map(|v| {
                        col()
                            .w_full()
                            .gap(2.0)
                            .pl(10.0)
                            .border(1.0, k.c.border_weak)
                            .padding(8.0)
                            .radius(k.radius.sm)
                            .child(meta(k, text::when(v.created_at)))
                            .child(
                                label(v.content.clone())
                                    .font(k.ty.ui)
                                    .color(k.c.text_muted)
                                    .wrap()
                                    .w_full(),
                            )
                    }));
                }
            }
            c
        }
        _ => nothing(k, "Empty."),
    };
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(section(k, title, content))
}

const LEVEL_WIDTH: f32 = 64.0;

fn by_kind(memories: &[Memory], k: &Kit) -> El {
    let cell = |t: String, ink, w: Option<f32>| {
        let e = label(t).font(k.ty.small.mono()).color(ink);
        match w {
            Some(w) => row().w(w).child(e),
            None => row().grow(1.0).child(e),
        }
    };
    let mut rows: Vec<El> = Vec::new();
    let mut head =
        row()
            .w_full()
            .gap(8.0)
            .py(6.0)
            .px(10.0)
            .child(cell("type".into(), k.c.text_muted, None));
    for l in Level::ALL {
        head = head.child(cell(l.as_str().into(), k.c.text_muted, Some(LEVEL_WIDTH)));
    }
    rows.push(head.child(cell("all".into(), k.c.text_muted, Some(LEVEL_WIDTH))));
    for kind in MemoryType::ALL {
        let of: Vec<&Memory> = active(memories).filter(|m| m.kind == *kind).collect();
        if of.is_empty() {
            continue;
        }
        let mut r = row()
            .w_full()
            .gap(8.0)
            .py(6.0)
            .px(10.0)
            .border(1.0, k.c.border_weak)
            .child(cell(text::words(kind.as_str()), k.c.text_base, None));
        for l in Level::ALL {
            let n = of.iter().filter(|m| m.level == *l).count();
            r = r.child(cell(
                n.to_string(),
                if n == 0 {
                    k.c.text_faint
                } else {
                    k.c.text_base
                },
                Some(LEVEL_WIDTH),
            ));
        }
        rows.push(r.child(cell(of.len().to_string(), k.c.text_base, Some(LEVEL_WIDTH))));
    }
    if rows.len() == 1 {
        return nothing(k, "No memories yet.");
    }
    col()
        .w_full()
        .radius(k.radius.md)
        .border(1.0, k.c.border_weak)
        .clip_rounded(k.radius.md)
        .children(rows)
}

pub fn tab(open: &Open, k: &Kit) -> El {
    let Some(memories) = &open.memories.value else {
        let body = match &open.memories.error {
            Some(error) => nothing(k, format!("The memories could not be read: {error}")),
            None => row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().build(k))
                .child(meta(k, "Reading…")),
        };
        return scroll("overview", col().w_full().child(body));
    };
    let content = col()
        .w_full()
        .gap(20.0)
        .child(stats(open, memories, k))
        .child(section(k, "Mood", mood(open, k)))
        .child(section(k, "Open threads", threads(memories, k)))
        .child(
            row()
                .w_full()
                .gap(16.0)
                .items_start()
                .child(soul_section(open, Section::AboutUser, k))
                .child(soul_section(open, Section::Relationship, k)),
        )
        .child(section(k, "By type and level", by_kind(memories, k)));
    scroll("overview", content)
}
