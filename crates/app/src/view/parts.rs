//! Pieces every tab uses: headings, paragraphs, boxes, marks, and a scrolling page.

use clanka_protocol::model::{Level, Memory};
use rune::{Color, El, ScrollSpec, col, row, text};
use rune_kit::{Badge, BadgeVariant, Kit};

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Plain,
    Warn,
}

pub fn heading(k: &Kit, t: impl Into<String>) -> El {
    text(t.into()).font(k.ty.small_medium).color(k.c.text_muted)
}

pub fn para(k: &Kit, t: impl Into<String>) -> El {
    text(t.into())
        .font(k.ty.ui)
        .color(k.c.text_base)
        .wrap()
        .w_full()
}

pub fn meta(k: &Kit, t: impl Into<String>) -> El {
    text(t.into())
        .font(k.ty.small.lh(16.0))
        .color(k.c.text_muted)
        .wrap()
        .w_full()
}

/// A command or path, in mono, which can be selected and copied.
pub fn code(k: &Kit, t: impl Into<String>) -> El {
    row()
        .w_full()
        .padding(10.0)
        .radius(k.radius.md)
        .fill(k.c.layer_02)
        .child(
            text(t.into())
                .font(k.ty.mono)
                .color(k.c.text_base)
                .wrap_anywhere()
                .selectable(true)
                .w_full(),
        )
}

/// A bordered box.
pub fn boxed(k: &Kit, tone: Tone) -> El {
    let (fill, border) = match tone {
        Tone::Plain => (k.c.layer_01, k.c.border_weak),
        Tone::Warn => (k.c.danger.bg, k.c.danger.border),
    };
    col()
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(k.radius.md)
        .fill(fill)
        .border(1.0, border)
}

pub fn notice(k: &Kit, tone: Tone, t: impl Into<String>) -> El {
    let ink = if tone == Tone::Warn {
        k.c.danger.fg
    } else {
        k.c.text_base
    };
    boxed(k, tone)
        .py(8.0)
        .child(text(t.into()).font(k.ty.ui).color(ink).wrap().w_full())
}

/// What stands in for something empty.
pub fn nothing(k: &Kit, t: impl Into<String>) -> El {
    boxed(k, Tone::Plain).child(meta(k, t))
}

pub fn section(k: &Kit, title: &str, content: El) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(heading(k, title))
        .child(content)
}

/// A column that scrolls inside the tab.
pub fn scroll(key: &str, content: El) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(content.pb(20.0))
}

/// A small coloured mark: a badge in the kit's tones, or one in the danger tone.
pub fn mark(k: &Kit, label: &str, tone: Mark) -> El {
    match tone {
        Mark::Neutral => Badge::new(label).build(k),
        Mark::Subtle => Badge::new(label).variant(BadgeVariant::Subtle).build(k),
        Mark::Accent => Badge::new(label).variant(BadgeVariant::Accent).build(k),
        Mark::Danger => pill(k, label, k.c.danger.bg, k.c.danger.fg),
    }
}

fn pill(k: &Kit, label: &str, fill: Color, ink: Color) -> El {
    row()
        .h(18.0)
        .px(6.0)
        .center()
        .radius(9.0)
        .fill(fill)
        .child(text(label.to_owned()).font(k.ty.small_medium).color(ink))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    Neutral,
    Subtle,
    Accent,
    Danger,
}

pub fn level(k: &Kit, level: Level) -> El {
    let tone = match level {
        Level::Faint => Mark::Subtle,
        Level::Normal => Mark::Neutral,
        Level::Vivid | Level::Seared => Mark::Accent,
    };
    mark(k, level.as_str(), tone)
}

/// What a memory is besides its type and level.
pub fn marks(k: &Kit, m: &Memory, unsaid: bool) -> El {
    let mut r = row().gap(6.0).flex_wrap();
    if m.status == clanka_protocol::model::Status::Superseded {
        r = r.child(mark(k, "replaced", Mark::Subtle));
    }
    if m.is_open_thread() && m.status == clanka_protocol::model::Status::Active {
        let hot = m.urgency == Some(clanka_protocol::model::Urgency::Hot);
        let word = m.urgency.map_or("open", |u| u.as_str());
        r = r.child(mark(
            k,
            word,
            if hot { Mark::Danger } else { Mark::Neutral },
        ));
    }
    if m.resolved_at.is_some() {
        r = r.child(mark(k, "closed", Mark::Subtle));
    }
    if m.dreamt {
        r = r.child(mark(k, "dreamt", Mark::Neutral));
    }
    if unsaid {
        r = r.child(mark(k, "fact never said", Mark::Danger));
    }
    r
}
