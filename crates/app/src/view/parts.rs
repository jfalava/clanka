//! Pieces every tab uses, on jfa.dev's components (`jfalava_ui_rune`): paragraphs, one-line
//! notes, section headings, marks, status dots and a scrolling page.
//!
//! Text here may quote a command between backticks, as the CLI's messages do: [`words`] sets
//! it as inline code rather than showing the backticks.

use clanka_protocol::model::{Level, Memory};
use jfalava_ui_rune::{Callout, Mark, Tone};
use rune::{Color, El, ScrollSpec, Span, Tx, col, el, rich, row};
use rune_kit::Kit;

pub use jfalava_ui_rune::words;

pub fn para(k: &Kit, t: impl Into<String>) -> El {
    words(k, t, k.ty.ui, k.c.text_base)
}

/// jfa.dev's `type-meta`, as `jfalava_ui_rune::meta`, with inline code.
pub fn meta(k: &Kit, t: impl Into<String>) -> El {
    words(k, t, k.ty.caption(), k.c.text_muted)
}

/// A callout's paragraph in its tone's ink, as `Callout::text` sets it, with inline code.
pub fn said(k: &Kit, tone: Tone, t: impl Into<String>) -> El {
    let ink = match tone {
        Tone::Warning => k.c.warning.fg,
        Tone::Danger => k.c.danger.fg,
        Tone::Success => k.c.success.fg,
        Tone::Accent => k.c.text_accent,
        Tone::Neutral | Tone::Subtle => k.c.text_base,
    };
    words(k, t, k.ty.ui, ink)
}

/// A callout of one paragraph, in the tone's ink.
pub fn notice(k: &Kit, tone: Tone, t: impl Into<String>) -> El {
    Callout::new(tone).child(said(k, tone, t)).build(k)
}

/// A status note: a note that is one `` `command` `` and nothing else is a command to copy,
/// any other a muted line.
pub fn note(k: &Kit, t: &str) -> El {
    match t.strip_prefix('`').and_then(|t| t.strip_suffix('`')) {
        Some(line) if !line.contains('`') => command(k, line),
        _ => meta(k, t),
    }
}

/// A command to run, in mono with a button that copies it.
pub fn command(k: &Kit, t: impl Into<String>) -> El {
    jfalava_ui_rune::command::<crate::state::App>(k, t)
}

/// What stands in for something empty: a muted line, unboxed.
pub fn nothing(k: &Kit, t: impl Into<String>) -> El {
    meta(k, t)
}

pub fn section(k: &Kit, title: &str, content: El) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(heading(k, title))
        .child(content)
}

/// A section's heading: the sans at 15 and 600, tracked tight (−0.025em), in the
/// case it is given. Mono labels are kept for the machine above a page's
/// title, and mono for what can be typed or is a number.
pub fn heading(k: &Kit, t: impl Into<String>) -> El {
    rune::text(t.into())
        .font(rune::TextStyle::new(15.0, 600.0).tracking(-0.375).lh(20.0))
        .color(k.c.text_base)
}

/// A settings group under a [`heading`], inset to line up with its rows'
/// text, as `SettingsGroup::titled` places its own mono one.
pub fn group(k: &Kit, title: impl Into<String>, group: jfalava_ui_rune::SettingsGroup) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(heading(k, title).key("heading").ml(14.0))
        .child(group.build(k))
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

/// A page's title when the app names the page itself (Home, Lore, Tidy, Toolbox): the
/// brand's page title, uppercase sans, at the size of the serif display a companion's
/// name takes, so every page's head is the same height. The serif is kept for what
/// people wrote.
pub fn title(k: &Kit, t: impl Into<String>) -> El {
    // `DISPLAY`'s size and leading, `PAGE_TITLE`'s tracking of −0.05em.
    jfalava_ui_rune::page_title(k, t)
        .font(rune::TextStyle::new(34.0, 600.0).tracking(-1.7).lh(38.0))
}

/// The sans slot's family: the brand's, or the system's in the Plain theme. The poll
/// puts it behind the slot when it changes.
pub fn sans(s: &crate::state::App) -> &'static str {
    if s.prefs.palette == crate::prefs::Palette::Plain {
        // CoreText's name for SF Pro, the app's only platform.
        "System Font"
    } else {
        jfalava_ui_rune::FAMILIES.0
    }
}

/// New York, macOS's own serif, by its family name and its file. The poll reads it from the
/// system when the Plain theme turns on; Apple's licence keeps it out of the app.
pub const NEW_YORK: (&str, &str) = (".New York", "/System/Library/Fonts/NewYork.ttf");

/// The family for names and what people type: the brand's serif, or New York in the Plain
/// theme (the sans slot, SF Pro, where it is missing).
pub fn serif(s: &crate::state::App) -> rune::Family {
    if s.prefs.palette == crate::prefs::Palette::Plain {
        rune::Family::Named(NEW_YORK.0)
    } else {
        jfalava_ui_rune::SERIF
    }
}

/// A companion's name at the head of its page, in [`jfalava_ui_rune::DISPLAY`]'s size.
pub fn display(s: &crate::state::App, k: &Kit, t: impl Into<String>) -> El {
    rune::text(t.into())
        .font(jfalava_ui_rune::DISPLAY.family(serif(s)))
        .color(k.c.text_base)
}

/// The style of a field people type in, as `jfalava_ui_rune::input`, in [`serif`]'s family.
pub fn input(s: &crate::state::App, k: &Kit) -> rune::TextStyle {
    jfalava_ui_rune::input(k).family(serif(s))
}

/// The docs' site, which the app links to rather than quoting the CLI.
pub const SITE: &str = "https://clanka.jfa.dev";

/// "Official docs", underlined in the accent as a link is, opening `path` of the docs' site.
pub fn docs(k: &Kit, path: &'static str) -> El {
    const WORDS: &str = "Official docs";
    let url = format!("{SITE}{path}");
    rich(
        WORDS,
        vec![Span {
            color: Some(k.c.text_accent),
            underline: Some(k.alpha(k.c.text_accent, 0.4)),
            ..Span::new(0, WORDS.len())
        }],
    )
    .font(k.ty.caption())
    .link(rune::Link::new(0..WORDS.len(), path).href(url.clone()))
    .on_link(move |_: &mut crate::state::App, _, tx| {
        let _ = tx.open_url(&url);
    })
}

/// A small round mark for a state: how a machine's connection stands, or a hot thread.
pub fn dot(color: Color) -> El {
    el().w(7.0).h(7.0).radius(3.5).fill(color)
}

/// How tall the sidebar's filled buttons are, and how wide the square ones.
pub const FILLED: f32 = 32.0;

/// Points between the window's edges and the sidebar's rows and buttons.
pub const CORNER: f32 = 12.0;

/// A filled button: `icon`, then `title` and `trailing` when given, on the second layer, at
/// [`FILLED`] points tall. With no title it is square. The sidebar's Settings and its toggle.
pub fn filled<S: 'static>(
    k: &Kit,
    icon: &'static rune::Icon,
    title: Option<&str>,
    name: &str,
    trailing: Option<El>,
    press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let glyph = rune::icon(icon, 16.0).color(k.c.text_muted);
    let mut b = row()
        .h(FILLED)
        .gap(8.0)
        .center_y()
        .radius(k.radius.md)
        .fill(k.c.layer_02)
        .hover_brightness(1.08)
        .press_brightness(0.96)
        .role("button")
        .label(name.to_owned())
        .help(name.to_owned())
        .focusable(true)
        .press_on_return()
        .on_press_tx(press);
    b = match title {
        Some(t) => b.px(10.0).child(glyph).child(
            rune::text(t.to_owned())
                .font(k.ty.ui)
                .color(k.c.text_base)
                .grow(1.0)
                .a11y_hidden(),
        ),
        None => b.w(FILLED).justify_center().child(glyph),
    };
    b.children(trailing)
}

/// Settings' gear, drawn as rune-kit draws its glyphs; rune-kit has none.
pub static GEAR: rune::Icon = rune::Icon {
    name: "clanka-gear",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="2.2" stroke="currentColor" fill="none"/><path d="M8 2V3.5M8 12.5V14M2 8H3.5M12.5 8H14M3.75 3.75L4.8 4.8M11.2 11.2L12.25 12.25M3.75 12.25L4.8 11.2M11.2 4.8L12.25 3.75" stroke="currentColor" stroke-linecap="round"/>"#,
};

/// Refresh's circling arrow, in the same stroke as [`GEAR`].
pub static REFRESH: rune::Icon = rune::Icon {
    name: "clanka-refresh",
    view: 16.0,
    body: r#"<path d="M13 8A5 5 0 1 1 11.5 4.5M13 2.5V5H10.5" stroke="currentColor" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Export…'s arrow out of a tray, in the same stroke as [`GEAR`].
pub static EXPORT: rune::Icon = rune::Icon {
    name: "clanka-export",
    view: 16.0,
    body: r#"<path d="M8 10V2.5M5.5 5L8 2.5L10.5 5M3 9V13H13V9" stroke="currentColor" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// The Toolbox's case with a handle, in the same stroke as [`GEAR`].
pub static TOOLBOX: rune::Icon = rune::Icon {
    name: "clanka-toolbox",
    view: 16.0,
    body: r#"<path d="M2.5 6H13.5V12.5H2.5ZM6 6V4H10V6M2.5 9H13.5" stroke="currentColor" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Lore's open book, in the same stroke as [`GEAR`].
pub static LORE: rune::Icon = rune::Icon {
    name: "clanka-lore",
    view: 16.0,
    body: r#"<path d="M8 4.5C6.5 3.5 4.5 3 2.5 3.5V12.5C4.5 12 6.5 12.5 8 13.5C9.5 12.5 11.5 12 13.5 12.5V3.5C11.5 3 9.5 3.5 8 4.5ZM8 4.5V13.5" stroke="currentColor" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Tidy's broom, in the same stroke as [`GEAR`].
pub static TIDY: rune::Icon = rune::Icon {
    name: "clanka-tidy",
    view: 16.0,
    body: r#"<path d="M13.5 2.5L8.5 7.5M6.5 5.5L10.5 9.5L8 13.5L2.5 8ZM4.75 10.75L7 8.5M6.5 12.25L8.5 10.25" stroke="currentColor" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// A companion's head and shoulders, in the same stroke as [`GEAR`].
pub static COMPANION: rune::Icon = rune::Icon {
    name: "clanka-companion",
    view: 16.0,
    body: r#"<circle cx="8" cy="5.5" r="2.5" stroke="currentColor" fill="none"/><path d="M3 13.5C3 10.75 5.25 9.5 8 9.5C10.75 9.5 13 10.75 13 13.5" stroke="currentColor" fill="none" stroke-linecap="round"/>"#,
};

/// A rule between rows of a list.
pub fn rule(k: &Kit) -> El {
    rune::rule(1.0, k.c.border_weak).w_full()
}

pub fn mark(k: &Kit, label: &str, tone: Tone) -> El {
    Mark::new(label).tone(tone).build(k)
}

/// A memory's level, marked only when it is not normal: most memories are.
pub fn level(k: &Kit, level: Level) -> Option<El> {
    let tone = match level {
        Level::Faint => Tone::Subtle,
        Level::Normal => return None,
        Level::Vivid | Level::Seared => Tone::Accent,
    };
    Some(mark(k, level.as_str(), tone))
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
