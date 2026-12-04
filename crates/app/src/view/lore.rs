//! The world's lore on a machine, which its companions share (the Lore
//! page): what the lint says, the entries, and the one open beside them with
//! its ledger. And a companion's Lore tab: its notes, and a strike of every
//! line it added since a time. Every change asks first.

use super::parts::{mark, meta, nothing, notice, para, scroll, section};
use crate::actions;
use crate::editor::{self, Target};
use crate::state::{App, LoreAsking, LorePage, Open, Period, Repair};
use crate::text;
use clanka_protocol::model::{LoreEntry, LoreLine, LoreListed};
use jfalava_ui_rune::{SettingsGroup, SettingsRow, Tone};
use rune::{Align, El, TextEdit, col, row, text as label};
use rune_kit::{
    Button, ButtonVariant, Cell, ControlSize, IconButton, IconButtonVariant, Kit, Select, Spinner,
    Table, TableColumn,
};
use std::borrow::Cow;

const PAGE: &str = "the Lore page is shown only for a machine's lore";

fn page_of(s: &App) -> &LorePage {
    s.lore.as_ref().expect(PAGE)
}

fn entries(s: &App) -> &[LoreListed] {
    s.lore
        .as_ref()
        .and_then(|p| p.index.value.as_ref())
        .map_or(&[][..], |i| &i.entries[..])
}

fn reading(k: &Kit) -> El {
    row()
        .gap(8.0)
        .center_y()
        .child(Spinner::new().build(k))
        .child(meta(k, "Reading…"))
}

/// The page. Not `wide`, an open entry takes the table's place, and Close
/// brings the table back.
pub fn page(s: &App, k: &Kit, wide: bool) -> El {
    let page = page_of(s);
    let mut head = col()
        .key("lore-head")
        .w_full()
        .pt(20.0)
        .gap(2.0)
        .window_drag()
        .child(jfalava_ui_rune::label(k, page.machine.clone()))
        .child(super::parts::title(k, "Lore"));
    if let Some(index) = &page.index.value {
        head = head.child(
            label(index.dir.clone())
                .font(k.ty.caption().mono())
                .color(k.c.text_faint)
                .truncate()
                .mt(4.0),
        );
    }
    let dismissed = |s: &mut App| {
        if let Some(page) = s.lore.as_mut() {
            page.status = Repair::Idle;
        }
    };
    let mut c = col()
        .key("lore-page")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(20.0)
        .pt(0.0)
        .gap(12.0)
        .child(head)
        .children(super::repair_status(
            &page.status,
            k,
            dismissed,
            |_: &mut App| {},
        ));
    // The lint is about the whole lore: on a narrow window an open entry gets the room.
    if wide || page.opened.is_none() {
        c = c.child(lint(page, k));
    }
    let new = Button::new("New entry…")
        .variant(ButtonVariant::Outline)
        .disabled(page.busy())
        .on_press(|s: &mut App| {
            actions::ask_lore(
                s,
                LoreAsking::New {
                    id: TextEdit::new(""),
                    title: TextEdit::new(""),
                },
            )
        })
        .build(k)
        .key("new-entry");
    let mut bar = row().w_full().gap(12.0).center_y().child(new);
    if wide {
        bar = bar.child(
            meta(
                k,
                "What every companion on this machine may know of the world: you write the \
                 entries; companions add lines to their ledgers, which you strike.",
            )
            .grow(1.0)
            .shrink(),
        );
    }
    c = c.child(bar);
    let Some(index) = &page.index.value else {
        return c.child(match &page.index.error {
            Some(error) => nothing(k, format!("The lore could not be read: {error}")),
            None => reading(k),
        });
    };
    let listing = if index.entries.is_empty() {
        col().w_full().grow(1.0).child(nothing(
            k,
            "No entries yet. New entry… writes the first, or a companion names one as it talks.",
        ))
    } else {
        col()
            .key("entries-frame")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .radius(k.radius.md)
            .border(1.0, k.c.border_weak)
            .clip_rounded(k.radius.md)
            .child(table(s, k).grow(1.0).min_h(0.0))
    };
    let mut middle = row().w_full().grow(1.0).min_h(0.0).gap(12.0);
    middle = match (page.opened.is_some(), wide) {
        (true, true) => middle
            .child(listing.grow(1.0).shrink().min_w(0.0))
            .child(opened(s, page, k).w(420.0)),
        (true, false) => middle.child(opened(s, page, k).grow(1.0).shrink().min_w(0.0)),
        (false, _) => middle.child(listing.grow(1.0).shrink().min_w(0.0)),
    };
    let mut count = text::plural(index.entries.len(), "entry", "entries");
    count.push('.');
    if !index.unread.is_empty() {
        count.push_str(&format!(
            " Not read, as no entry is named so: {}.",
            index.unread.join(", ")
        ));
    }
    c.child(middle).child(meta(k, count).pb(12.0))
}

fn lint(page: &LorePage, k: &Kit) -> El {
    let Some(l) = &page.lint.value else {
        return match &page.lint.error {
            Some(error) => nothing(k, format!("The lore could not be linted: {error}")),
            None => col(),
        };
    };
    if l.errors.is_empty() && l.warnings.is_empty() {
        return col();
    }
    let mut c = col().key("lore-lint").w_full().gap(6.0);
    if !l.errors.is_empty() {
        c = c.child(notice(
            k,
            Tone::Danger,
            match l.errors.len() {
                1 => format!(
                    "An error keeps companions from reading the lore: {}",
                    l.errors[0]
                ),
                n => format!(
                    "{n} errors keep companions from reading the lore: {}",
                    l.errors.join("; ")
                ),
            },
        ));
    }
    c.children(
        l.warnings
            .iter()
            .map(|w| notice(k, Tone::Warning, w.clone())),
    )
}

fn table(s: &App, k: &Kit) -> El {
    let kit = k.clone();
    let mut t = Table::new(
        |s: &App| &page_of(s).table,
        |s: &mut App| &mut s.lore.as_mut().expect(PAGE).table,
        |s: &App| entries(s).len(),
        |s: &App, i| Cow::Owned(entries(s).get(i).map_or(String::new(), |e| e.id.clone())),
    )
    .name("Entries");
    // With an entry open beside it the table is narrow: the title is in the pane.
    if page_of(s).opened.is_some() {
        t = t.column(TableColumn::new("id", "Entry").flex(1.0).min(140.0));
    } else {
        t = t
            .column(TableColumn::new("id", "Entry").width(170.0))
            .column(TableColumn::new("title", "Title").flex(1.0).min(140.0));
    }
    t.column(
        TableColumn::new("standing", "Lines")
            .width(64.0)
            .align(Align::End),
    )
    .column(
        TableColumn::new("state", "")
            .label("State")
            .width(84.0)
            .resizable(false),
    )
    .cell(move |s: &App, i, column| {
        let Some(e) = entries(s).get(i) else {
            return Cell::text("");
        };
        match column {
            "id" => Cell::text(e.id.clone()).mono(),
            "title" => match (&e.title, &e.error) {
                (_, Some(error)) => Cell::text(error.clone()).muted(),
                (Some(title), None) => Cell::text(title.clone()),
                (None, None) => Cell::text(String::new()),
            },
            "standing" => Cell::text(e.standing.to_string()).muted(),
            _ => match (&e.error, e.stub, e.sealed) {
                (Some(_), ..) => Cell::el(mark(&kit, "error", Tone::Danger)),
                (None, true, _) => Cell::el(mark(&kit, "stub", Tone::Neutral)),
                (None, _, true) => Cell::el(mark(&kit, "sealed", Tone::Neutral)),
                _ => Cell::text(""),
            },
        }
    })
    .on_select(|s: &mut App, id, _| actions::open_entry(s, id.to_string()))
    .build(s, k)
}

/// The entry open beside the table: its text and what stands in its ledger.
fn opened(s: &App, page: &LorePage, k: &Kit) -> El {
    let id = page.opened.clone().unwrap_or_default();
    let mut top = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            label(id.clone())
                .font(k.ty.ui_medium.mono())
                .color(k.c.text_base)
                .truncate()
                .shrink(),
        )
        .child(rune::el().grow(1.0))
        .child(
            IconButton::new(k.glyph.close)
                .variant(IconButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .label("Close the entry")
                .on_press(actions::close_entry)
                .build(k)
                .key("close-entry"),
        );
    let body = match (&page.entry.value, &page.entry.error) {
        (_, Some(error)) => nothing(k, format!("The entry could not be read: {error}")),
        (Some(entry), None) if entry.id == id => entry_body(s, page, entry, k),
        _ => reading(k),
    };
    if let Some(e) = page.entry.value.as_ref().filter(|e| e.id == id) {
        let mut marks = row().gap(6.0);
        if e.stub {
            marks = marks.child(mark(k, "stub", Tone::Neutral));
        }
        if e.sealed {
            marks = marks.child(mark(k, "sealed", Tone::Neutral));
        }
        top = top.child(marks);
    }
    col()
        .key("entry")
        .h_full()
        .min_h(0.0)
        .border(1.0, k.c.border_weak)
        .radius(k.radius.md)
        .child(scroll(
            "entry-scroll",
            col()
                .w_full()
                .gap(16.0)
                .padding(12.0)
                .child(top)
                .child(body),
        ))
}

fn entry_body(s: &App, page: &LorePage, e: &LoreEntry, k: &Kit) -> El {
    let busy = page.busy();
    let editing = s.editing.as_ref();
    let here = editing.filter(|ed| ed.is(&page.machine, &Target::Lore(e.id.clone())));
    let mut c = col()
        .w_full()
        .gap(16.0)
        .child(para(k, e.title.clone()).font(k.ty.ui_medium));
    match here {
        Some(edit) => c = c.child(super::soul::session(edit, k, true)),
        None => {
            let entry = e.id.clone();
            let redigest = e.digest.is_some() || !e.lines.is_empty();
            let buttons = row()
                .gap(8.0)
                .child(
                    Button::new("Edit…")
                        .variant(ButtonVariant::Contrast)
                        .disabled(editing.is_some())
                        .on_press(editor::begin_lore)
                        .build(k)
                        .key("edit-entry"),
                )
                .child(
                    Button::new("Redigest…")
                        .variant(ButtonVariant::Outline)
                        .disabled(busy || e.sealed || !redigest)
                        .on_press(move |s: &mut App| {
                            let companion = opened_companions(s).first().map(|(id, _)| *id);
                            actions::ask_lore(
                                s,
                                LoreAsking::Redigest {
                                    entry: entry.clone(),
                                    companion,
                                },
                            )
                        })
                        .build(k)
                        .key("redigest"),
                );
            c = c.child(buttons);
            if let Some(edit) = editing {
                c = c.child(meta(k, format!("Finish editing {} first.", edit.name)));
            }
        }
    }
    if e.stub {
        c = c.child(meta(
            k,
            "A stub: a companion named it, and nobody has written it yet. Edit… writes it.",
        ));
    } else {
        let text = col().w_full().gap(8.0).children(
            e.text
                .split("\n\n")
                .filter(|p| !p.trim().is_empty())
                .map(|p| para(k, p.trim().to_owned())),
        );
        c = c.child(text.key("entry-text"));
    }
    if let Some(digest) = &e.digest {
        c = c.child(section(k, "Digest", line(k, &e.id, digest, busy, "strike")));
    }
    if !e.anchored.is_empty() {
        let anchored = col().w_full().gap(8.0).children(e.anchored.iter().map(|a| {
            col()
                .w_full()
                .gap(4.0)
                .child(meta(k, format!("Makes this untrue: “{}”", a.quote)))
                .child(line(k, &e.id, &a.line, busy, "strike-anchored"))
        }));
        c = c.child(section(k, "Against the text", anchored));
    }
    let lines = if e.lines.is_empty() {
        nothing(k, "No line stands in its ledger.")
    } else {
        col()
            .w_full()
            .gap(8.0)
            .children(e.lines.iter().map(|l| line(k, &e.id, l, busy, "strike")))
    };
    c = c.child(section(k, "Lines", lines.key("entry-lines")));
    let mut hidden = Vec::new();
    if e.struck > 0 {
        hidden.push(format!(
            "{} struck",
            text::plural(e.struck, "line", "lines")
        ));
    }
    if e.unreadable > 0 {
        hidden.push(format!("{} unreadable", e.unreadable));
    }
    if !hidden.is_empty() {
        c = c.child(meta(k, format!("Not shown: {}.", hidden.join(", "))));
    }
    c
}

/// The companions on the page's machine with a database, so a model to run on.
pub(super) fn opened_companions(s: &App) -> Vec<(uuid::Uuid, String)> {
    let Some(page) = &s.lore else {
        return Vec::new();
    };
    s.machine(&page.machine)
        .and_then(|m| m.companions.value.as_ref())
        .into_iter()
        .flatten()
        .filter(|l| l.db_bytes.is_some())
        .filter_map(|l| Some((l.id?, l.name.clone()?)))
        .collect()
}

/// Who wrote a line, how they know it and when, in one line.
pub(super) fn byline(l: &LoreLine) -> String {
    let who = if l.by == "user" { "you" } else { &l.name };
    let how = l
        .provenance
        .map(|p| format!(", {}", text::words(p.as_str())))
        .unwrap_or_default();
    format!(
        "[{}] {} by {who}{how} · {}",
        l.short,
        l.kind.as_str(),
        text::short(l.at, text::now_ms())
    )
}

/// A ledger line with its Strike…, keyed `<key>/<short ID>`: a line that
/// contradicts the text is shown twice.
fn line(k: &Kit, entry: &str, l: &LoreLine, busy: bool, key: &str) -> El {
    let (entry, struck) = (entry.to_owned(), l.clone());
    col()
        .w_full()
        .gap(4.0)
        .padding(8.0)
        .radius(k.radius.md)
        .border(1.0, k.c.border_weak)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(meta(k, byline(l)).grow(1.0).shrink())
                .child(
                    Button::new("Strike…")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .disabled(busy)
                        .on_press(move |s: &mut App| {
                            actions::ask_lore(
                                s,
                                LoreAsking::Strike {
                                    entry: entry.clone(),
                                    line: struck.clone(),
                                },
                            )
                        })
                        .build(k)
                        .key(format!("{key}/{}", l.short)),
                ),
        )
        .child(para(k, l.text.clone()))
}

// THE COMPANION'S LORE TAB

pub fn tab(s: &App, open: &Open, k: &Kit, layer: &mut Vec<El>) -> El {
    let busy = open.repairing();
    let notes = match (&open.notes.value, &open.notes.error) {
        (_, Some(error)) => nothing(k, format!("The notes could not be read: {error}")),
        (None, None) => reading(k),
        (Some(notes), None) if notes.is_empty() => {
            nothing(k, format!("{} keeps no notes on the lore.", open.name))
        }
        (Some(notes), None) => col().w_full().gap(8.0).children(notes.iter().map(|n| {
            let note = n.clone();
            let released = match &n.released {
                Some(line) => format!(", released as [{}]", text::short_id(line)),
                None => String::new(),
            };
            row()
                .w_full()
                .gap(12.0)
                .items_start()
                .padding(8.0)
                .radius(k.radius.md)
                .border(1.0, k.c.border_weak)
                .child(
                    col()
                        .gap(4.0)
                        .grow(1.0)
                        .shrink()
                        .child(meta(
                            k,
                            format!(
                                "#{} on {} · {}{released} · {}",
                                n.id,
                                n.entry,
                                text::words(n.provenance.as_str()),
                                text::day(n.created_at)
                            ),
                        ))
                        .child(para(k, n.text.clone())),
                )
                .child(
                    Button::new("Forget…")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .disabled(busy)
                        .on_press(move |s: &mut App| actions::ask_forget(s, note.clone()))
                        .build(k)
                        .key(format!("forget/{}", n.id)),
                )
        })),
    };
    let labels: Vec<&str> = Period::ALL.iter().map(|p| p.label()).collect();
    let period = Select::new("strike-period", &labels)
        .label("Since")
        .width(150.0)
        .current(Some(open.strike_period.label()))
        .open(s.menu == Some("strike-period"))
        .on_toggle(|s: &mut App| {
            s.menu = if s.menu == Some("strike-period") {
                None
            } else {
                Some("strike-period")
            }
        })
        .on_close(|s: &mut App| s.menu = None)
        .on_choose(|s: &mut App, v: &str, _| {
            if let Some(p) = Period::ALL.iter().copied().find(|p| p.label() == v) {
                actions::set_strike_period(s, p);
            }
        })
        .build(k, layer);
    let strike = SettingsGroup::titled("Strike what it added")
        .row(
            SettingsRow::new("Strike its lines")
                .description(format!(
                    "Hides every line {} added to the lore in that time, in every entry, from \
                     every reader. Each stays in its ledger with your strike after it. You see \
                     how many first.",
                    open.name
                ))
                .control(
                    row().gap(8.0).center_y().child(period).child(
                        Button::new("Strike…")
                            .variant(ButtonVariant::Outline)
                            .disabled(busy)
                            .on_press(actions::ask_strike_by)
                            .build(k)
                            .key("ask-strike-by"),
                    ),
                ),
        )
        .build(k)
        .key("strike-by");
    scroll(
        "lore-tab",
        col()
            .key("lore-tab-body")
            .w_full()
            .gap(24.0)
            .child(section(
                k,
                "Notes",
                col()
                    .w_full()
                    .gap(8.0)
                    .child(meta(
                        k,
                        "What it keeps for itself about entries, newest first. A released note \
                         is also a line in the entry's ledger, which forgetting leaves there.",
                    ))
                    .child(notes.key("notes")),
            ))
            .child(strike),
    )
}
