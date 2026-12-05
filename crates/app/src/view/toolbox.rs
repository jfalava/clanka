//! The Toolbox: the app's own tools. Find tics reads a reply on This Mac;
//! Check recall runs a cases file against a companion, as `clanka eval` does.

use super::parts::{meta, para, said, scroll};
use crate::actions;
use crate::state::{App, ToolboxTab};
use clanka_protocol::model::{EvalCase, EvalReport, TicKind};
use jfalava_ui_rune::{Callout, Tabs, Tone};
use rune::{El, FileDialogOptions, Tx, col, row};
use rune_kit::{Button, ButtonVariant, Kit, Select, Spinner, TextArea};

/// What a cases file looks like, as `clanka help eval` shows it.
const EXAMPLE: &str = "[[case]]\nquery = \"how was the concert\"\nexpect = [\"Laura\", \"concert\"]\n\
                       reject = [\"dentist\"]";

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

pub fn page(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let head = col()
        .key("toolbox-head")
        .w_full()
        .pt(20.0)
        .gap(2.0)
        .window_drag()
        .child(jfalava_ui_rune::label(k, "The app"))
        .child(super::parts::title(k, "Toolbox"));
    let labels: Vec<&str> = ToolboxTab::ALL.iter().map(|t| t.label()).collect();
    let current = ToolboxTab::ALL
        .iter()
        .position(|t| *t == s.toolbox_tab)
        .unwrap_or(0);
    // A tab a tool, as a companion's page has a tab a view.
    let tabs = Tabs::new("toolbox-tabs")
        .label("Tools")
        .tabs(labels)
        .selected(current)
        .on_select(|s: &mut App, i, _| s.toolbox_tab = ToolboxTab::ALL[i])
        .build(k);
    let body = match s.toolbox_tab {
        ToolboxTab::Tics => tics(s, k),
        ToolboxTab::Recall => check_recall(s, k, layer),
    };
    let panel = col()
        // The tabpanel the selected tab names as what it controls.
        .key(format!("toolbox-tabs-panel-{current}"))
        .role("tabpanel")
        .labelled_by(format!("toolbox-tabs-tab-{current}"))
        .label(ToolboxTab::ALL[current].label())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(scroll(
            "toolbox",
            col().key("toolbox-body").w_full().pt(4.0).child(body),
        ));
    col()
        .key("toolbox-page")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(20.0)
        .pt(0.0)
        .gap(12.0)
        .child(head)
        .child(tabs)
        .child(panel)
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
            .child(said(
                k,
                Tone::Danger,
                format!("It could not be read: {why}"),
            ))
            .build(k),
        (Some(replies), None, None) => {
            let tics: Vec<_> = replies.iter().flat_map(|r| &r.tics).collect();
            if tics.is_empty() {
                Callout::new(Tone::Success)
                    .child(said(k, Tone::Success, "No tics in this reply."))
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
    // Under the field, as Check recall's: the result's length never moves it.
    col()
        .w_full()
        .gap(12.0)
        .child(field)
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
        .child(found.key("tics-found"))
}

/// A picker of the Toolbox: its key and label, its choices and the one shown.
fn picker(
    s: &App,
    k: &Kit,
    (key, label): (&'static str, &str),
    labels: &[String],
    current: Option<&str>,
    choose: impl Fn(&mut App, &str) + Clone + 'static,
    layer: &mut Vec<El>,
) -> El {
    Select::new(key, labels)
        .label(label)
        .width(220.0)
        .current(current)
        .open(s.menu == Some(key))
        .on_toggle(move |s: &mut App| s.menu = if s.menu == Some(key) { None } else { Some(key) })
        .on_close(|s: &mut App| s.menu = None)
        .on_choose(move |s: &mut App, v: &str, _| choose(s, v))
        .build(k, layer)
}

fn check_recall(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let Some(c) = &s.recall_check else {
        return meta(k, "Open the Toolbox again to check recall.");
    };
    let machines: Vec<String> = s
        .machines
        .iter()
        .filter(|m| matches!(m.link, crate::state::Link::Connected(_)))
        .map(|m| m.name.clone())
        .collect();
    let companions = actions::recallable(s, &c.machine);
    let names: Vec<String> = companions.iter().map(|(_, n)| n.clone()).collect();
    let current = c
        .companion
        .and_then(|id| companions.iter().find(|(c, _)| *c == id))
        .map(|(_, n)| n.as_str());
    let pickers = row()
        .w_full()
        .gap(12.0)
        .child(picker(
            s,
            k,
            ("eval-machine", "Machine"),
            &machines,
            Some(c.machine.as_str()),
            |s, v| actions::check_on(s, v.to_owned()),
            layer,
        ))
        .child(picker(
            s,
            k,
            ("eval-companion", "Companion"),
            &names,
            current,
            move |s, v| {
                let machine = s.recall_check.as_ref().map(|c| c.machine.clone());
                let id = machine.and_then(|m| {
                    actions::recallable(s, &m)
                        .into_iter()
                        .find(|(_, n)| n == v)
                        .map(|(id, _)| id)
                });
                if let Some(id) = id {
                    actions::check_companion(s, id);
                }
            },
            layer,
        ));
    let field = TextArea::new(&c.cases)
        .label("Cases")
        .placeholder(EXAMPLE)
        .width(None)
        .rows(8)
        .on_edit(|s: &mut App| match s.recall_check.as_mut() {
            Some(c) => &mut c.cases,
            None => &mut s.scratch,
        })
        .build(k)
        .key("eval-cases");
    let running = c.report.loading.is_some();
    let found = match (&c.report.value, &c.report.error, c.report.loading) {
        (_, _, Some(id)) => {
            let said = s
                .machine(&c.machine)
                .and_then(|m| m.client.as_ref())
                .and_then(|cl| cl.pending(id))
                .and_then(|p| p.progress.as_ref())
                .map_or_else(|| "Recalling…".to_owned(), |p| p.message.clone());
            row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().size(12.0).build(k))
                .child(meta(k, said))
        }
        (_, Some(why), None) => Callout::new(Tone::Danger)
            .child(said(k, Tone::Danger, format!("It was not checked: {why}")))
            .build(k),
        (Some(report), None, None) => report_of(k, report),
        (None, None, None) => meta(
            k,
            "Each case is a query the user might say, the texts that should come up and those \
             that should not, matched against the memories it recalls. It only reads, on the \
             companion's machine, so `[recall]` in config.toml can be tuned against a real \
             memory.",
        ),
    };
    // The file is read on this Mac and its text sent, so it serves a check
    // on any machine.
    let mut buttons = Vec::new();
    if !c.machine.is_empty() {
        buttons.push(
            Button::new("Choose…")
                .variant(ButtonVariant::Outline)
                .disabled(running)
                .on_press_tx(|_: &mut App, tx: &mut Tx| {
                    let options = FileDialogOptions {
                        title: "A cases file".into(),
                        ..FileDialogOptions::new()
                    };
                    tx.open_file(options, |s: &mut App, result, _| match result {
                        Ok(Some(path)) => actions::cases_from(s, &path),
                        Ok(None) => {}
                        Err(e) => {
                            if let Some(c) = s.recall_check.as_mut() {
                                c.error = Some(format!("The file dialog did not open: {e}"));
                            }
                        }
                    });
                })
                .build(k)
                .key("eval-choose"),
        );
    }
    if running {
        buttons.push(
            Button::new("Stop")
                .variant(ButtonVariant::Ghost)
                .on_press(actions::stop_check)
                .build(k)
                .key("eval-stop"),
        );
    }
    buttons.push(
        Button::new("Check recall")
            .variant(ButtonVariant::Contrast)
            .disabled(running || c.companion.is_none() || c.cases.text.trim().is_empty())
            .on_press(actions::check_recall)
            .build(k)
            .key("check-recall"),
    );
    let mut body = col().w_full().gap(12.0).child(pickers);
    if companions.is_empty() {
        body = body.child(meta(
            k,
            format!(
                "No companion on {} has a memory yet: one is made the first time it opens.",
                c.machine
            ),
        ));
    }
    // The buttons sit under the field, so the report growing case by case
    // never pushes them down the page.
    body = body
        .child(field)
        .child(row().w_full().gap(8.0).justify_end().children(buttons));
    if let Some(why) = &c.error {
        body = body.child(
            Callout::new(Tone::Danger)
                .child(said(k, Tone::Danger, why.clone()))
                .build(k)
                .key("eval-error"),
        );
    }
    body.child(found.key("eval-found"))
}

/// The totals, then each case: what came up and where, what was missed and
/// what came up that should not have.
fn report_of(k: &Kit, r: &EvalReport) -> El {
    let (tone, title) = if r.passed() {
        (
            Tone::Success,
            "Everything expected came up, and nothing rejected.",
        )
    } else {
        (
            Tone::Warning,
            "Some of it did not come up as the cases say.",
        )
    };
    let totals = format!(
        "{} of {} expected memories came up (mean reciprocal rank {:.2}); {} unwanted.",
        r.found, r.expected, r.mean_rank, r.unwanted
    );
    col()
        .w_full()
        .gap(12.0)
        .child(
            Callout::new(tone)
                .child(said(k, tone, title))
                .child(meta(k, totals))
                .build(k)
                .key("eval-totals"),
        )
        .children(
            r.cases
                .iter()
                .enumerate()
                .map(|(i, case)| case_of(k, case).key(format!("eval-case/{i}"))),
        )
}

fn case_of(k: &Kit, case: &EvalCase) -> El {
    let line = |mark: El, text: String| {
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(mark)
            .child(para(k, text))
    };
    let mut c = col()
        .w_full()
        .gap(4.0)
        .child(para(k, format!("“{}”", case.query)))
        .child(meta(
            k,
            crate::text::plural(case.recalled, "memory recalled", "memories recalled"),
        ));
    for hit in &case.expected {
        c = c.child(match hit.rank {
            Some(rank) => line(
                super::parts::mark(k, "came up", Tone::Success),
                format!("“{}” at {rank}", hit.text),
            ),
            None => line(
                super::parts::mark(k, "missed", Tone::Danger),
                format!("“{}”", hit.text),
            ),
        });
    }
    for hit in &case.unwanted {
        c = c.child(line(
            super::parts::mark(k, "unwanted", Tone::Warning),
            format!("“{}” at {}", hit.text, hit.rank.unwrap_or_default()),
        ));
    }
    c
}
