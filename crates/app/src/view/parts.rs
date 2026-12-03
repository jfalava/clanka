//! Pieces every tab uses, on jfa.dev's components (`jfalava_ui_rune`): paragraphs, one-line
//! notes, section headings, marks, and a scrolling page.

use clanka_protocol::model::{Level, Memory};
use jfalava_ui_rune::{Callout, Mark, Tone, label, meta};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::Kit;

pub fn para(k: &Kit, t: impl Into<String>) -> El {
    text(t.into())
        .font(k.ty.ui)
        .color(k.c.text_base)
        .wrap()
        .w_full()
}

/// A callout of one paragraph.
pub fn notice(k: &Kit, tone: Tone, t: impl Into<String>) -> El {
    Callout::new(tone).text(k, t).build(k)
}

/// What stands in for something empty.
pub fn nothing(k: &Kit, t: impl Into<String>) -> El {
    Callout::new(Tone::Neutral).child(meta(k, t)).build(k)
}

pub fn section(k: &Kit, title: &str, content: El) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(label(k, title))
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

pub fn mark(k: &Kit, label: &str, tone: Tone) -> El {
    Mark::new(label).tone(tone).build(k)
}

pub fn level(k: &Kit, level: Level) -> El {
    let tone = match level {
        Level::Faint => Tone::Subtle,
        Level::Normal => Tone::Neutral,
        Level::Vivid | Level::Seared => Tone::Accent,
    };
    mark(k, level.as_str(), tone)
}

/// What a memory is besides its type and level.
pub fn marks(k: &Kit, m: &Memory, unsaid: bool) -> El {
    let mut r = row().gap(6.0).flex_wrap();
    if m.status == clanka_protocol::model::Status::Superseded {
        r = r.child(mark(k, "replaced", Tone::Subtle));
    }
    if m.is_open_thread() && m.status == clanka_protocol::model::Status::Active {
        let hot = m.urgency == Some(clanka_protocol::model::Urgency::Hot);
        let word = m.urgency.map_or("open", |u| u.as_str());
        r = r.child(mark(
            k,
            word,
            if hot { Tone::Danger } else { Tone::Neutral },
        ));
    }
    if m.resolved_at.is_some() {
        r = r.child(mark(k, "closed", Tone::Subtle));
    }
    if m.dreamt {
        r = r.child(mark(k, "dreamt", Tone::Neutral));
    }
    if unsaid {
        r = r.child(mark(k, "fact never said", Tone::Danger));
    }
    r
}
