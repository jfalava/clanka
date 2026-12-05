//! Home: the page the app opens on, shown again only when the page shown was on a
//! machine that is removed; no button leads back to it. What the app is, how each
//! machine stands and what to do about it, and, with Settings' Look for chores at
//! launch on, the chores tidy found on each.

use super::parts::{dot, meta, rule, scroll, words};
use super::{advice, link_word};
use crate::actions;
use crate::state::{App, Link, Machine, SettingsTab, whose};
use clanka_protocol::model::ChoreState;
use jfalava_ui_rune::label;
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Spinner};

/// How many chores a machine's row names; the rest are counted.
const NAMED: usize = 3;

pub fn page(s: &App, k: &Kit) -> El {
    let head = col()
        .key("home-head")
        .w_full()
        .pt(20.0)
        .gap(6.0)
        .window_drag()
        // The logo goes here, above the title, once there is one.
        .child(super::parts::title(k, "Clanka"))
        .child(meta(
            k,
            "A macOS app for reading and repairing your companions, on this Mac and on other \
             machines over SSH.",
        ))
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(inline(k, env!("CARGO_PKG_VERSION")))
                .child(inline(k, "·"))
                .child(super::parts::docs(k, "/app/").key("home-docs")),
        );
    let mut body = col().key("home-body").w_full().gap(24.0);
    if let Some(start) = start_here(s, k) {
        body = body.child(start);
    }
    body = body.child(machines(s, k));
    col()
        .key("home-page")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(20.0)
        .pt(0.0)
        .gap(16.0)
        .child(head)
        .child(scroll("home", body))
}

/// A muted caption as wide as its words, to sit beside something on a row.
fn inline(k: &Kit, t: &str) -> El {
    rune::text(t.to_owned())
        .font(k.ty.caption())
        .color(k.c.text_muted)
}

/// The three ways to a first companion, while This Mac answers and has none.
fn start_here(s: &App, k: &Kit) -> Option<El> {
    let mac = s.machines.iter().find(|m| !m.remote)?;
    let none = matches!(mac.link, Link::Connected(_))
        && mac.companions.value.as_ref().is_some_and(Vec::is_empty);
    if !none {
        return None;
    }
    let item = |title: &str, key: &str, act: fn(&mut App, String)| {
        let name = mac.name.clone();
        Button::new(title)
            .variant(ButtonVariant::Outline)
            .on_press(move |s: &mut App| act(s, name.clone()))
            .build(k)
            .key(key.to_owned())
    };
    Some(
        col()
            .key("home-start")
            .w_full()
            .gap(8.0)
            .child(label(k, "Start here").ml(16.0))
            .child(
                col()
                    .w_full()
                    .padding(16.0)
                    .gap(12.0)
                    .fill(k.c.layer_01)
                    .border(1.0, k.c.border_weak)
                    .radius(k.radius.xl)
                    .child(meta(k, format!("{} has no companion yet.", mac.name)))
                    .child(
                        row()
                            .gap(8.0)
                            .child(item("New companion…", "home-new", actions::begin_new))
                            .child(item(
                                "Draft with the model…",
                                "home-draft",
                                actions::begin_draft,
                            ))
                            .child(item("Import…", "home-import", actions::begin_import)),
                    ),
            ),
    )
}

fn machines(s: &App, k: &Kit) -> El {
    let mut list = col()
        .w_full()
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_weak)
        .radius(k.radius.xl)
        .key("home-machines");
    for (i, m) in s.machines.iter().enumerate() {
        if i > 0 {
            list = list.child(row().w_full().px(16.0).child(rule(k)));
        }
        list = list.child(machine(s, m, k));
    }
    col()
        .w_full()
        .gap(8.0)
        .child(label(k, "Machines").ml(16.0))
        .child(list)
        .child(
            row().w_full().justify_end().child(
                Button::new("Add Machine…")
                    .on_press_tx(|s: &mut App, tx| {
                        actions::open_settings(s, tx, Some(SettingsTab::Machines));
                        actions::begin_adding(s);
                    })
                    .build(k)
                    .key("home-add-machine"),
            ),
        )
}

/// A machine's row: its dot, name and state, what to do about it, and the button that does it.
fn machine(s: &App, m: &Machine, k: &Kit) -> El {
    let (word, ink) = link_word(m, k);
    let small = |title: &str| {
        Button::new(title)
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Small)
    };
    let name = m.name.clone();
    let mut buttons = row().gap(6.0).center_y();
    let mut lines = col().w_full().gap(4.0);
    let summary = match &m.link {
        Link::Connected(_) => {
            buttons = buttons.child(
                small("Open Tidy")
                    .on_press(move |s: &mut App| actions::select_tidy(s, name.clone()))
                    .build(k)
                    .key(format!("home-tidy/{}", m.name)),
            );
            lines = connected_lines(s, m, k, lines);
            match &m.companions.value {
                Some(listed) => format!(
                    "{word} · {}",
                    crate::text::plural(listed.len(), "companion", "companions")
                ),
                None => word,
            }
        }
        Link::Connecting => {
            buttons = buttons.child(Spinner::new().size(12.0).build(k));
            word
        }
        Link::Idle | Link::Failed(_) | Link::Mismatch(_) => {
            if let Some(advice) = advice(m) {
                lines = lines.child(meta(k, advice));
            }
            let again = name.clone();
            buttons = buttons
                .child(
                    small("Try Again")
                        .on_press(move |s: &mut App| actions::connect(s, &again))
                        .build(k)
                        .key(format!("home-retry/{}", m.name)),
                )
                .child(
                    small("More Info")
                        .variant(ButtonVariant::Ghost)
                        .on_press_tx(move |s: &mut App, tx| {
                            s.machine_open = Some(name.clone());
                            actions::open_settings(s, tx, Some(SettingsTab::Machines));
                        })
                        .build(k)
                        .key(format!("home-more/{}", m.name)),
                );
            word
        }
    };
    let head = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(row().w(12.0).h(12.0).center().child(dot(ink)))
        .child(
            rune::text(m.name.clone())
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        )
        .child(
            rune::text(summary)
                .font(k.ty.caption())
                .color(k.c.text_muted)
                .truncate()
                .shrink(),
        )
        .child(rune::el().grow(1.0))
        .child(buttons);
    col()
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(6.0)
        .child(head)
        // Under the name, past the dot.
        .child(lines.pl(22.0))
        .key(format!("home-machine/{}", m.name))
}

/// A caption line in `ink`: a warning or an error among the row's muted lines.
fn toned(k: &Kit, ink: rune::Color, t: impl Into<String>) -> El {
    words(k, t, k.ty.caption(), ink)
}

/// What a connected machine needs: its model first, then its chores with the switch
/// on, else what `list` already said.
fn connected_lines(s: &App, m: &Machine, k: &Kit, mut lines: El) -> El {
    let missing = m.model_missing();
    if missing {
        lines = lines.child(toned(
            k,
            k.c.warning.fg,
            "Its embedding model is not here, so no companion opens. Open Tidy to download it.",
        ));
    }
    let on = s.prefs.chores_at_launch;
    let chores = &m.chores;
    // A look is out, or the `list` the first look waits for.
    let looking =
        chores.loading.is_some() || (chores.value.is_none() && m.companions.loading.is_some());
    if on && looking {
        return lines.child(
            row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().size(12.0).build(k))
                .child(inline(k, "Looking for chores…")),
        );
    }
    if let (true, Some(error)) = (on, &chores.error) {
        return lines.child(toned(
            k,
            k.c.danger.fg,
            format!("Tidy could not look: {error}"),
        ));
    }
    let Some(report) = chores.value.as_ref().filter(|_| on) else {
        // With no report and nothing out, what `list` said.
        if missing {
            return lines;
        }
        let unloaded = m
            .companions
            .value
            .as_ref()
            .map_or(0, |l| l.iter().filter(|c| c.id.is_none()).count());
        return lines.child(meta(
            k,
            match unloaded {
                0 => "Open Tidy to look for chores.".to_owned(),
                1 => "1 soul.md does not load.".to_owned(),
                n => format!("{n} soul.md files do not load."),
            },
        ));
    };
    if report.left == 0 {
        return lines.child(meta(k, "Nothing to do."));
    }
    // Each section's chores left, in the report's order.
    let left: Vec<Vec<String>> = report
        .sections
        .iter()
        .map(|section| {
            section
                .chores
                .iter()
                .filter(|c| c.state() == ChoreState::Left)
                .map(|c| {
                    format!(
                        "{}: {}",
                        whose(&section.head),
                        super::tidy::chore_title(c, missing)
                    )
                })
                .collect()
        })
        .collect();
    // One from each companion before a second from any, so Home says which need something.
    let deepest = left.iter().map(Vec::len).max().unwrap_or(0);
    let named: Vec<&String> = (0..deepest)
        .flat_map(|round| left.iter().filter_map(move |l| l.get(round)))
        .take(NAMED)
        .collect();
    let more = report.left.saturating_sub(named.len());
    lines = lines.child(meta(
        k,
        format!(
            "{} left:",
            crate::text::plural(report.left, "chore", "chores")
        ),
    ));
    for line in named {
        lines = lines.child(meta(k, line.clone()));
    }
    if more > 0 {
        lines = lines.child(meta(k, format!("and {more} more.")));
    }
    lines
}
