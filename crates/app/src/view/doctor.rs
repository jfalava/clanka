//! The Doctor tab. With the switch off it says whether the companion is
//! frozen and how to turn repairs on; with it on, a settings row for each
//! repair. Deleting everything is never a button: the tab shows the command.

use super::parts::{meta, nothing, notice, para, scroll, section};
use crate::actions;
use crate::machines::shell_quote;
use crate::state::{App, Asking, Open, Tab};
use clanka_protocol::model::Session;
use jfalava_ui_rune::{SettingsGroup, SettingsRow, Tone, code};
use rune::{El, col};
use rune_kit::{Button, ButtonVariant, Kit};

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
    let freeze = SettingsRow::new(if o.frozen { "Frozen" } else { "Not frozen" })
        .description(if o.frozen {
            "Nothing writes to this memory, in any process that has the companion open, and \
             nothing said meanwhile is recorded. Rolling back and re-reading work only now. \
             Unfreeze when you are done."
        } else {
            "Freezing stops every write to this memory, in every process that has the \
             companion open, until you unfreeze. Nothing said meanwhile is recorded. Rolling \
             back and re-reading need it."
        })
        .control(if o.frozen {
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
        })
        .key("card-freeze");
    let session = SettingsRow::new(match o.session {
        Session::Dream => "A dream is open",
        Session::Conversation => "A conversation is open",
        Session::None => "No conversation is open",
    })
    .description(
        "Ending a conversation that was left open keeps it from running into the next one. It \
         ends without a night, and the memories already written from it stay. An open dream is \
         dropped with nothing kept. Works frozen or not.",
    )
    .control(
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
    )
    .key("card-session");
    let reread = match &o.model {
        Some(model) => format!("Re-reading asks {model}, and needs the freeze."),
        None => "Re-reading is off: config.toml has no [model] for this companion.".into(),
    };
    let memories = SettingsRow::new("Delete or re-read memories")
        .description(format!(
            "Tick them in Memories. A delete first shows the turns that leave the transcript with \
             them. {reread}"
        ))
        .control(
            Button::new("Go to Memories")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut App| actions::show_tab(s, Tab::Memories))
                .build(k)
                .key("go-memories"),
        )
        .key("card-memories");
    let rollback = SettingsRow::new("Roll back")
        .description(
            "Pick a write in the Log to put the memory back as it was before it. You see what \
             would be removed, restored and reopened before anything changes. Needs the freeze.",
        )
        .control(
            Button::new("Go to Log")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut App| actions::show_tab(s, Tab::Log))
                .build(k)
                .key("go-log"),
        )
        .key("card-rollback");
    let rebuild = SettingsRow::new("Rebuild vectors")
        .description(format!(
            "Embeds every memory again with the embedding model config.toml names, and replaces \
             the vectors all at once. Anything that has {} open, such as a Hermes gateway, fails \
             its turns until it is restarted. Cancel stops it before the swap, with nothing \
             changed.",
            open.name
        ))
        .control(
            Button::new("Rebuild vectors…")
                .variant(ButtonVariant::Outline)
                .disabled(busy || !s.doctor_on() || !s.ever_opened(&open.key))
                .on_press(actions::ask_reembed)
                .build(k)
                .key("ask-rebuild"),
        )
        .key("card-rebuild");
    let everything = col()
        .w_full()
        .gap(8.0)
        .child(meta(
            k,
            "Not in the app. It deletes every memory, the whole transcript and every session, \
             and nothing brings them back. While frozen, in a terminal on this companion's \
             machine:",
        ))
        .child(
            code(
                k,
                format!("clanka doctor delete-all {}", shell_quote(&o.soul)),
            )
            .key("delete-all-command"),
        );
    scroll(
        "doctor",
        col()
            .key("doctor-on")
            .w_full()
            .gap(24.0)
            .child(
                SettingsGroup::titled("Repairs")
                    .row(freeze)
                    .row(session)
                    .row(memories)
                    .row(rollback)
                    .row(rebuild)
                    .build(k),
            )
            .child(section(k, "Delete everything", everything).key("card-delete-all")),
    )
}
