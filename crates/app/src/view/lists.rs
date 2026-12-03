//! The Recall tab (what a query brings up) and the Log tab (every write,
//! newest first, with a rollback on each when the doctor is on).

use super::parts::{level, meta, nothing, para};
use crate::actions;
use crate::state::{App, Open, Period, Tab};
use crate::text;
use clanka_protocol::model::WriteEntry;
use rune::{Align, El, col, row};
use rune_kit::{
    Button, ButtonVariant, Cell, ControlSize, Kit, Select, Spinner, Table, TableColumn, TextInput,
};
use std::borrow::Cow;

fn frame(key: &str, k: &Kit, table: El) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(k.radius.md)
        .border(1.0, k.c.border_weak)
        .clip_rounded(k.radius.md)
        .child(table.grow(1.0).min_h(0.0))
}

fn reading(k: &Kit) -> El {
    row()
        .gap(8.0)
        .center_y()
        .child(Spinner::new().build(k))
        .child(meta(k, "Reading…"))
}

fn open_of(s: &App) -> &Open {
    s.open
        .as_ref()
        .expect("a tab is shown only for an open companion")
}

fn open_mut(s: &mut App) -> &mut Open {
    s.open
        .as_mut()
        .expect("a tab is shown only for an open companion")
}

// RECALL

fn found(s: &App) -> &[clanka_protocol::model::Recalled] {
    open_of(s)
        .found
        .value
        .as_ref()
        .map_or(&[][..], |f| &f.found[..])
}

fn found_table(k: &Kit) -> Table<App> {
    let kit = k.clone();
    Table::new(
        |s: &App| &open_of(s).recall_table,
        |s: &mut App| &mut open_mut(s).recall_table,
        move |s: &App| found(s).len(),
        move |s: &App, i| Cow::Owned(found(s)[i].memory.id.to_string()),
    )
    .name("Found")
    .column(
        TableColumn::new("relevance", "Relevance")
            .width(100.0)
            .align(Align::End),
    )
    .column(
        TableColumn::new("score", "Score")
            .width(64.0)
            .align(Align::End),
    )
    .column(TableColumn::new("id", "#").width(56.0).align(Align::End))
    .column(TableColumn::new("kind", "Type").width(110.0))
    .column(TableColumn::new("level", "Level").width(78.0))
    .column(TableColumn::new("memory", "Memory").flex(1.0).min(160.0))
    .cell(move |s: &App, i, column| {
        let r = &found(s)[i];
        match column {
            "relevance" => Cell::text(format!("{:.2}", r.relevance)).mono(),
            "score" => Cell::text(format!("{:.2}", r.score)).mono(),
            "id" => Cell::text(format!("#{}", r.memory.id)).mono().muted(),
            "kind" => Cell::text(text::words(r.memory.kind.as_str())),
            "level" => Cell::el(level(&kit, r.memory.level)),
            _ => Cell::text(r.memory.interpretation.clone()),
        }
    })
    // A memory found opens in Memories, with its facts and history.
    .on_open(|s: &mut App, id, _| {
        if let Ok(id) = id.parse() {
            actions::show_tab(s, Tab::Memories);
            actions::open_memory(s, id);
        }
    })
}

pub fn recall(s: &App, open: &Open, k: &Kit) -> El {
    let field = TextInput::new(&open.query)
        // What people type, in the brand's serif, as jfa.dev sets inputs.
        .text_style(jfalava_ui_rune::input(k))
        .label("What you would say")
        .placeholder("What you would say, such as: how was the concert")
        .width(None)
        .on_edit(|s: &mut App| match s.open.as_mut() {
            Some(open) => &mut open.query,
            None => &mut s.scratch,
        })
        .on_submit(|s: &mut App, _| actions::recall(s))
        .build(k)
        .key("query")
        .grow(1.0)
        .shrink();
    let busy = open.found.loading.is_some();
    let ask = Button::new("Recall")
        .variant(ButtonVariant::Contrast)
        // A newer query replaces one still running, which is cancelled.
        .disabled(open.query.text.trim().is_empty())
        .on_press(actions::recall)
        .build(k)
        .key("recall");
    let mut c = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .child(row().w_full().gap(8.0).center_y().child(field).child(ask));
    if let Some(error) = &open.found.error {
        c = c.child(nothing(k, format!("Memory could not be searched: {error}")));
    }
    if busy {
        c = c.child(reading(k));
    }
    match &open.found.value {
        None if open.found.error.is_none() && !busy => c.child(nothing(
            k,
            "The search a turn runs, on the query alone: how close each memory is to it, and its \
             score after level, age, mood and open threads.",
        )),
        None => c,
        Some(found) => {
            let shown = if found.found.is_empty() {
                nothing(k, "Nothing comes up for this.")
            } else {
                frame("found-frame", k, found_table(k).build(s, k))
            };
            c.child(para(k, format!("For “{}”", open.asked)).font(k.ty.ui_medium))
                .child(shown)
                .child(
                    meta(
                        k,
                        format!(
                            "{} of at most {} memories (min_relevance {}, min_score {}). Nothing \
                             was marked as recalled.",
                            found.found.len(),
                            found.limit,
                            found.min_relevance,
                            found.min_score
                        ),
                    )
                    .key("recall-note")
                    .pb(12.0),
                )
        }
    }
}

// LOG

/// The log newest first: entry `i` of the table.
fn entry(s: &App, i: usize) -> Option<&WriteEntry> {
    let log = open_of(s).log.value.as_ref()?;
    log.get(log.len().checked_sub(i + 1)?)
}

/// What a write did, as a phrase: `write_memory` to memory 7 reads `Write memory #7`, and
/// `set_mood` to the mood `Set mood`.
fn what(e: &WriteEntry) -> String {
    let action = text::words(&e.action);
    let target = text::words(&e.target);
    let mut phrase = if action.ends_with(&target) {
        action
    } else {
        format!("{action} {target}")
    };
    if let Some(id) = e.target_id {
        phrase.push_str(&format!(" #{id}"));
    }
    if let Some(first) = phrase.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    phrase
}

fn log_table(s: &App, k: &Kit) -> El {
    let doctor = s.doctor_on();
    let kit = k.clone();
    let mut t = Table::new(
        |s: &App| &open_of(s).log_table,
        |s: &mut App| &mut open_mut(s).log_table,
        |s: &App| open_of(s).log.value.as_ref().map_or(0, Vec::len),
        |s: &App, i| Cow::Owned(entry(s, i).map_or(String::new(), |e| e.id.to_string())),
    )
    .name("Writes")
    .column(TableColumn::new("when", "When (UTC)").width(120.0))
    .column(TableColumn::new("actor", "By").width(72.0))
    .column(TableColumn::new("action", "What").width(200.0))
    .column(TableColumn::new("payload", "Details").flex(1.0).min(120.0));
    if doctor {
        t = t.column(
            TableColumn::new("rollback", "")
                .label("Roll back")
                .width(112.0)
                .resizable(false),
        );
    }
    let now = text::now_ms();
    t.cell(move |s: &App, i, column| {
        let Some(e) = entry(s, i) else {
            return Cell::text("");
        };
        match column {
            "when" => Cell::text(text::short(e.created_at, now)),
            "actor" => Cell::text(e.actor.clone()).muted(),
            "action" => Cell::text(what(e)),
            "rollback" => {
                let open = open_of(s);
                let entry = e.clone();
                let id = e.id;
                Cell::el(
                    Button::new("Roll back…")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .help(if open.frozen() {
                            "Undo this write and every later one"
                        } else {
                            "Freeze first: a rollback runs only while nothing else writes"
                        })
                        .disabled(!open.frozen() || open.repairing())
                        .on_press(move |s: &mut App| actions::ask_rollback(s, entry.clone()))
                        .build(&kit)
                        .key(format!("rollback/{id}")),
                )
            }
            _ => Cell::text(text::details(&e.payload)).muted(),
        }
    })
    .build(s, k)
}

pub fn log(s: &App, open: &Open, k: &Kit, layer: &mut Vec<El>) -> El {
    let labels: Vec<&str> = Period::ALL.iter().map(|p| p.label()).collect();
    let period = Select::new("period", &labels)
        .label("Period")
        .width(150.0)
        .current(Some(open.period.label()))
        .open(s.menu == Some("period"))
        .on_toggle(|s: &mut App| {
            s.menu = if s.menu == Some("period") {
                None
            } else {
                Some("period")
            }
        })
        .on_close(|s: &mut App| s.menu = None)
        .on_choose(|s: &mut App, v: &str, _| {
            if let Some(p) = Period::ALL.iter().copied().find(|p| p.label() == v) {
                actions::set_period(s, p);
            }
        })
        .build(k, layer);
    let mut words = String::from(
        "Every write to the memory, newest first, in UTC. `clanka doctor log` prints the \
         times as `clanka doctor rollback --to` takes them.",
    );
    if s.doctor_on() {
        words.push_str(if open.frozen() {
            " Rolling back to a write undoes it and every write after it."
        } else {
            " To roll back to a write, freeze first."
        });
    }
    let mut c = col().w_full().h_full().min_h(0.0).gap(10.0).child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(period)
            .child(para(k, words).grow(1.0).shrink()),
    );
    if let Some(error) = &open.log.error {
        c = c.child(nothing(k, format!("The log could not be read: {error}")));
    }
    match &open.log.value {
        None if open.log.error.is_none() => c.child(reading(k)),
        None => c,
        Some(log) if log.is_empty() => c.child(nothing(k, "Nothing was written in this period.")),
        Some(_) => c
            .child(frame("log-frame", k, log_table(s, k)))
            .child(rune::el().h(12.0)),
    }
}
