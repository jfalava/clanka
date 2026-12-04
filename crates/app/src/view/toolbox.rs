//! The Toolbox: the app's own tools, which answer no one companion. Find tics
//! is its first; Check recall comes last in release 3.

use super::parts::{meta, para, scroll, section};
use crate::actions;
use crate::state::App;
use clanka_protocol::model::TicKind;
use jfalava_ui_rune::{Callout, Tone};
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, Kit, Spinner, TextArea};

/// A tic's kind in words, as `clanka tics` names it.
fn tic_name(kind: TicKind) -> &'static str {
    match kind {
        TicKind::Negation => "Negation-first reveal",
        TicKind::Label => "Significance label",
        TicKind::Fragments => "Clipped fragments",
        TicKind::Maxim => "Closing maxim",
    }
}

/// What to write instead, as `clanka tics` says it.
fn tic_instead(kind: TicKind) -> &'static str {
    match kind {
        TicKind::Negation => "Say what it is without first saying what it is not.",
        TicKind::Label => "Say the thing without calling it the real, whole or only one.",
        TicKind::Fragments => "Write whole sentences.",
        TicKind::Maxim => "End on something said to the person, not a general truth.",
    }
}

pub fn page(s: &App, k: &Kit) -> El {
    let head = col()
        .key("toolbox-head")
        .w_full()
        .pt(20.0)
        .gap(2.0)
        .window_drag()
        .child(jfalava_ui_rune::label(k, "The app"))
        .child(super::parts::title(k, "Toolbox"));
    let body =
        col()
            .key("toolbox-body")
            .w_full()
            .gap(24.0)
            .child(section(k, "Find tics", tics(s, k)));
    col()
        .key("toolbox-page")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(20.0)
        .pt(0.0)
        .gap(12.0)
        .child(head)
        .child(scroll("toolbox", body))
}

fn tics(s: &App, k: &Kit) -> El {
    let Some(t) = &s.tics else {
        return meta(k, "Open the Toolbox again to find tics.");
    };
    let field = TextArea::new(&t.reply)
        .label("A reply")
        .placeholder("Paste one reply a model wrote.")
        .width(None)
        .rows(7)
        .on_edit(|s: &mut App| match s.tics.as_mut() {
            Some(t) => &mut t.reply,
            None => &mut s.scratch,
        })
        .build(k)
        .key("tics-reply");
    let found = match (&t.found.value, &t.found.error, t.found.loading) {
        (_, _, Some(_)) => row()
            .gap(8.0)
            .center_y()
            .child(Spinner::new().size(12.0).build(k))
            .child(meta(k, "Reading…")),
        (_, Some(why), None) => Callout::new(Tone::Danger)
            .text(k, format!("It could not be read: {why}"))
            .build(k),
        (Some(replies), None, None) => {
            let tics: Vec<_> = replies.iter().flat_map(|r| &r.tics).collect();
            if tics.is_empty() {
                Callout::new(Tone::Success)
                    .text(k, "No tics in this reply.")
                    .build(k)
            } else {
                Callout::new(Tone::Neutral)
                    .build(k)
                    .child(para(
                        k,
                        crate::text::plural(tics.len(), "tic", "tics") + ":",
                    ))
                    .children(tics.iter().map(|tic| {
                        col()
                            .w_full()
                            .gap(2.0)
                            .mt(6.0)
                            .child(para(k, format!("{}: “{}”", tic_name(tic.kind), tic.quote)))
                            .child(meta(k, tic_instead(tic.kind)))
                    }))
            }
        }
        (None, None, None) => meta(
            k,
            "The shapes of sentence a model repeats: a reveal that first says what something is \
             not, a significance label, clipped fragments, a closing maxim. One reply at a time, \
             read on this Mac.",
        ),
    };
    col()
        .w_full()
        .gap(12.0)
        .child(field)
        .child(found.key("tics-found"))
        .child(
            row().w_full().justify_end().child(
                Button::new("Find tics")
                    .variant(ButtonVariant::Contrast)
                    .disabled(t.reply.text.trim().is_empty() || t.found.loading.is_some())
                    .on_press(actions::find_tics)
                    .build(k)
                    .key("find-tics"),
            ),
        )
}
