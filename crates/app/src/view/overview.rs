//! The Overview tab: counts, mood and note, open threads, the soul sections
//! the companion writes itself with their earlier versions, and memories by
//! type and level.

use super::parts::{dot, mark, meta, nothing, para, rule, scroll, section};
use crate::actions;
use crate::state::{App, Open, Tab};
use crate::text;
use clanka_protocol::model::{Level, Memory, MemoryType, Section, Status, Urgency};
use jfalava_ui_rune::Tone;
use rune::{El, col, row, text as label};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Spinner};

fn active(memories: &[Memory]) -> impl Iterator<Item = &Memory> {
    memories.iter().filter(|m| m.status == Status::Active)
}

/// The counts on one line: a number, then what it counts. Only facts never said, the one that
/// asks for a look, is marked when there are any.
fn stats(open: &Open, memories: &[Memory], k: &Kit) -> El {
    let current = active(memories).count();
    let threads = active(memories).filter(|m| m.is_open_thread()).count();
    let seared = active(memories)
        .filter(|m| m.level == Level::Seared)
        .count();
    let unsaid = open.unsaid().len();
    let stat =
        |value: usize, what: &str, warn: bool| {
            let mut r = row().gap(6.0).center_y();
            if warn && value > 0 {
                r = r.child(dot(k.c.danger.fg));
            }
            r.child(label(value.to_string()).font(k.ty.ui_medium.mono()).color(
                if warn && value > 0 {
                    k.c.danger.fg
                } else {
                    k.c.text_base
                },
            ))
            .child(label(what.to_owned()).font(k.ty.ui).color(k.c.text_muted))
        };
    row()
        .key("stats")
        .w_full()
        .gap(20.0)
        .flex_wrap()
        .child(stat(current, "memories", false))
        .child(stat(memories.len() - current, "replaced", false))
        .child(stat(threads, "open threads", false))
        .child(stat(seared, "seared", false))
        .child(stat(unsaid, "facts never said", true))
}

/// A mood value, −1 to +1, as a short track filled from its middle.
fn meter(k: &Kit, v: f64) -> El {
    const W: f32 = 72.0;
    let v = v.clamp(-1.0, 1.0) as f32;
    let half = W / 2.0;
    let fill = (half * v.abs()).max(1.0);
    let left = if v < 0.0 { half - fill } else { half };
    rune::el().w(W).h(4.0).radius(2.0).fill(k.c.layer_02).child(
        rune::el()
            .absolute(left, 0.0)
            .w(fill)
            .h(4.0)
            .radius(2.0)
            .fill(k.c.text_muted),
    )
}

fn mood(open: &Open, k: &Kit) -> El {
    let Some(o) = &open.overview.value else {
        return nothing(k, "Reading…");
    };
    let Some(m) = &o.mood else {
        return nothing(k, "Not set yet.");
    };
    let dial = |name: &str, v: f64| {
        row()
            .gap(10.0)
            .center_y()
            .child(
                label(name.to_owned())
                    .font(k.ty.ui)
                    .color(k.c.text_muted)
                    .w(56.0),
            )
            .child(meter(k, v))
            .child(
                label(text::signed(v))
                    .font(k.ty.ui.mono())
                    .color(k.c.text_base),
            )
    };
    let mut c = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(28.0)
                .flex_wrap()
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
    col()
        .w_full()
        .gap(2.0)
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
            let mut c = col()
                .w_full()
                .gap(8.0)
                .child(para(k, now.content.clone()))
                .child(meta(k, format!("Written {}", text::when(now.created_at))));
            if !earlier.is_empty() {
                let unfolded = open.earlier.contains(&name);
                let word = text::plural(earlier.len(), "earlier version", "earlier versions");
                c = c.child(
                    row().child(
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
                    ),
                );
                if unfolded {
                    c = c.children(earlier.iter().rev().map(|v| {
                        col()
                            .w_full()
                            .gap(2.0)
                            .pl(12.0)
                            .border_sides([0.0, 0.0, 0.0, 2.0], k.c.border_weak)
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
    // Counts in mono, so they line up; the words in the sans.
    let cell = |t: String, ink, w: Option<f32>| {
        let number = t.chars().all(|c| c.is_ascii_digit());
        let e = label(t)
            .font(if number {
                k.ty.small.mono()
            } else {
                k.ty.small
            })
            .color(ink);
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
        .child(rule(k))
        .child(section(k, "Mood", mood(open, k)))
        .child(rule(k))
        .child(section(k, "Open threads", threads(memories, k)))
        .child(rule(k))
        .child(
            row()
                .w_full()
                .gap(16.0)
                .items_start()
                .child(soul_section(open, Section::AboutUser, k))
                .child(soul_section(open, Section::Relationship, k)),
        )
        .child(rule(k))
        .child(section(k, "By type and level", by_kind(memories, k)));
    scroll("overview", content)
}
