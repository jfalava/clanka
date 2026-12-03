//! The Doctor tab. With the switch off it says whether the companion is
//! frozen and how to turn repairs on; with it on, a card for each repair.
//! Deleting everything is never a button: the card shows the command.

use super::parts::{nothing, notice, para, scroll};
use crate::actions;
use crate::machines::shell_quote;
use crate::state::{App, Asking, Open, Tab};
use clanka_protocol::model::Session;
use jfalava_ui_rune::{Callout, Tone, code, meta};
use rune::{El, col, row, text as label};
use rune_kit::{Button, ButtonVariant, Kit};

fn card(k: &Kit, key: &str, title: &str, words: El, action: Option<El>) -> El {
    Callout::new(Tone::Neutral)
        .build(k)
        .key(key.to_owned())
        .child(
            row()
                .w_full()
                .gap(16.0)
                .items_start()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            label(title.to_owned())
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base),
                        )
                        .child(words),
                )
                .children(action),
        )
}

fn frozen_line(frozen: bool) -> &'static str {
    if frozen {
        "Frozen: nothing writes to this memory."
    } else {
        "Not frozen: conversations write to this memory."
    }
}

pub fn tab(s: &App, open: &Open, k: &Kit) -> El {
    let Some(o) = &open.overview.value else {
        return scroll("doctor", nothing(k, "Reading…"));
    };
    if !s.doctor_on() {
        let c = col()
            .key("doctor-off")
            .w_full()
            .gap(12.0)
            .child(notice(
                k,
                Tone::Neutral,
                "Repairs are off. Turn on the Doctor switch in the toolbar to freeze, end a \
                 conversation, delete, re-read or roll back this companion's memory; it stays on \
                 for this companion until you turn it off or quit. The same repairs are in \
                 `clanka doctor`.",
            ))
            .child(para(k, frozen_line(o.frozen)).key("frozen-line"));
        return scroll("doctor", c);
    }
    let busy = open.repairing();
    let freeze = card(
        k,
        "card-freeze",
        if o.frozen { "Frozen" } else { "Not frozen" },
        meta(
            k,
            if o.frozen {
                "Nothing writes to this memory, in any process that has the companion open, and \
                 nothing said meanwhile is recorded. Rolling back and re-reading work only now. \
                 Unfreeze when you are done."
            } else {
                "Freezing stops every write to this memory, in every process that has the \
                 companion open, until you unfreeze. Nothing said meanwhile is recorded. Rolling \
                 back and re-reading need it."
            },
        ),
        Some(if o.frozen {
            Button::new("Unfreeze")
                .variant(ButtonVariant::Outline)
                .disabled(busy)
                .on_press(|s: &mut App| actions::freeze(s, false))
                .build(k)
                .key("unfreeze")
        } else {
            Button::new("Freeze")
                .variant(ButtonVariant::Contrast)
                .disabled(busy)
                .on_press(|s: &mut App| actions::freeze(s, true))
                .build(k)
                .key("freeze")
        }),
    );
    let session = card(
        k,
        "card-session",
        match o.session {
            Session::Dream => "A dream is open",
            Session::Conversation => "A conversation is open",
            Session::None => "No conversation is open",
        },
        meta(
            k,
            "Ending a conversation that was left open keeps it from running into the next one. \
             It ends without a night, and the memories already written from it stay. An open \
             dream is dropped with nothing kept. Works frozen or not.",
        ),
        Some(
            Button::new(if o.session == Session::Dream {
                "Drop the dream…"
            } else {
                "End the conversation…"
            })
            .variant(ButtonVariant::Outline)
            .disabled(busy || o.session == Session::None)
            .on_press(|s: &mut App| actions::ask(s, Asking::EndSession))
            .build(k)
            .key("ask-end-session"),
        ),
    );
    let reread = match &o.model {
        Some(model) => format!("Re-reading asks {model}, and needs the freeze."),
        None => "Re-reading is off: config.toml has no [model] for this companion.".into(),
    };
    let memories = card(
        k,
        "card-memories",
        "Delete or re-read memories",
        meta(
            k,
            format!(
                "Tick them in Memories. A delete first shows the turns that leave the transcript \
                 with them. {reread}"
            ),
        ),
        Some(
            Button::new("Go to Memories")
                .variant(ButtonVariant::Outline)
                .on_press(|s: &mut App| actions::show_tab(s, Tab::Memories))
                .build(k)
                .key("go-memories"),
        ),
    );
    let rollback = card(
        k,
        "card-rollback",
        "Roll back",
        meta(
            k,
            "Pick a write in the Log to put the memory back as it was before it. You see what \
             would be removed, restored and reopened before anything changes. Needs the freeze.",
        ),
        Some(
            Button::new("Go to Log")
                .variant(ButtonVariant::Outline)
                .on_press(|s: &mut App| actions::show_tab(s, Tab::Log))
                .build(k)
                .key("go-log"),
        ),
    );
    let everything = card(
        k,
        "card-delete-all",
        "Delete everything",
        col()
            .w_full()
            .gap(8.0)
            .child(meta(
                k,
                "Not in the app. It deletes every memory, the whole transcript and every \
                 session, and nothing brings them back. While frozen, in a terminal on this \
                 companion's machine:",
            ))
            .child(
                code(
                    k,
                    format!("clanka doctor delete-all {}", shell_quote(&o.soul)),
                )
                .key("delete-all-command"),
            ),
        None,
    );
    scroll(
        "doctor",
        col()
            .key("doctor-on")
            .w_full()
            .gap(10.0)
            .child(freeze)
            .child(session)
            .child(memories)
            .child(rollback)
            .child(everything),
    )
}
