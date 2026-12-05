//! The Tidy page: what needs looking after on a machine. The embedding model
//! its config.toml names comes first, with Download, then tidy's report,
//! section by section, each chore in the app's words with the place that
//! settles it, and the three buttons that do the page's own chores.

use super::parts::{mark, meta, nothing, notice, scroll};
use crate::actions;
use crate::state::{App, Chores, CompanionKey, Repair, Tab, TidyPage, whose};
use crate::text;
use clanka_protocol::model::{Chore, ChoreState, TidyHead, TidyReport, TidyStep};
use jfalava_ui_rune::{SettingsGroup, SettingsRow, Tone};
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Select, Spinner};
use uuid::Uuid;

const EVERY: &str = "Every companion and the lore";

fn page_of(s: &App) -> &TidyPage {
    s.tidy
        .as_ref()
        .expect("the Tidy page is shown only for a machine's Tidy")
}

/// Where a chore is settled, when it is not by the page's own buttons.
enum Go {
    Nowhere,
    Tab(Tab),
    /// Memories, showing the facts never said alone.
    Unsaid,
    Lore(Option<String>),
}

/// A chore's title as this page gives it, for Home.
pub(super) fn chore_title(chore: &Chore, model_missing: bool) -> String {
    worded(chore, model_missing).0
}

/// A chore in the app's words: what it is, what to do about it, and where.
fn worded(chore: &Chore, model_missing: bool) -> (String, String, Go) {
    let n = |count: usize, one: &str, many: &str| text::plural(count, one, many);
    let (title, says, go) = match chore {
        Chore::DoesNotLoad { error } => (
            "Its soul.md does not load".into(),
            error.clone(),
            Go::Nowhere,
        ),
        Chore::SoulLint { warning } => (
            "Its soul.md's lint warns".into(),
            warning.clone(),
            Go::Tab(Tab::Soul),
        ),
        Chore::MissingGrant { grant } => (
            format!("It is granted lore that is not here: {grant}"),
            "Its soul.md names an entry this machine's lore does not have.".into(),
            Go::Tab(Tab::Soul),
        ),
        Chore::NeverOpened => (
            "Never opened".into(),
            "It has no memory yet; its first conversation makes one.".into(),
            Go::Nowhere,
        ),
        Chore::Snapshot { .. } => (
            "Took a snapshot first".into(),
            "Its Doctor tab's Snapshots goes back to it.".into(),
            Go::Tab(Tab::Doctor),
        ),
        Chore::StaleVectors => (
            "Its vectors are from another embedding model".into(),
            "It does not open until they are rebuilt. Do the chores… rebuilds them.".into(),
            Go::Nowhere,
        ),
        Chore::Rebuilt { memories } => (
            format!(
                "Rebuilt the vectors of {}",
                n(*memories, "memory", "memories")
            ),
            "Restart anything that has it open, such as a Hermes gateway: until then its turns \
             fail. The snapshot taken before is on its Doctor tab."
                .into(),
            Go::Tab(Tab::Doctor),
        ),
        Chore::Skipped { step, error } => {
            let what = match step {
                TidyStep::Snapshotting => "Taking a snapshot first",
                TidyStep::Rebuilding => "Rebuilding its vectors",
                TidyStep::Opening => "Opening it",
                TidyStep::Compacting => "Compacting its database",
            };
            // A look reports a skipped open too: only the chores' own steps
            // are Do the chores…'s to try again.
            let again = match step {
                TidyStep::Opening => "Refresh looks again",
                TidyStep::Snapshotting | TidyStep::Rebuilding | TidyStep::Compacting => {
                    "Do the chores… tries again"
                }
            };
            match error {
                None => (
                    format!("{what} was skipped"),
                    format!(
                        "Another process was writing to it, such as a Hermes gateway. {again} \
                         when it is idle."
                    ),
                    Go::Nowhere,
                ),
                Some(error) => (
                    format!("{what} failed"),
                    format!("{error}. {again}."),
                    Go::Nowhere,
                ),
            }
        }
        Chore::DoesNotOpen { .. } if model_missing => (
            "It does not open without the embedding model".into(),
            "Download the model above.".into(),
            Go::Nowhere,
        ),
        Chore::DoesNotOpen { error } => ("It does not open".into(), error.clone(), Go::Nowhere),
        Chore::PersonaChanged => (
            "Its persona changed since its memories were written".into(),
            "Nothing talks to it until you choose on its Soul tab: continue, update or fork."
                .into(),
            Go::Tab(Tab::Soul),
        ),
        Chore::Frozen => (
            "Frozen by the doctor".into(),
            "Nothing writes to its memory until it is unfrozen on its Doctor tab.".into(),
            Go::Tab(Tab::Doctor),
        ),
        Chore::UnsaidFacts { facts } => (
            format!(
                "{} never said in the turns they cite",
                n(*facts, "fact", "facts")
            ),
            "Memories shows them alone, to delete or re-read.".into(),
            Go::Unsaid,
        ),
        Chore::OpenConversation { days } => (
            format!(
                "A conversation open for {}",
                n(usize::try_from(*days).unwrap_or(0), "day", "days")
            ),
            "Sleep on it, or end it on its Doctor tab.".into(),
            Go::Tab(Tab::Doctor),
        ),
        Chore::Unslept { nights } => (
            format!("{} never slept on", n(*nights, "night", "nights")),
            "Sleep on the nights left… sleeps on them, on its model.".into(),
            Go::Nowhere,
        ),
        Chore::NoModelToSleep { nights } => (
            format!(
                "{} never slept on, and no model to sleep with",
                n(*nights, "night", "nights")
            ),
            "config.toml names no [model] for it.".into(),
            Go::Nowhere,
        ),
        Chore::Slept { nights } => (
            format!("Slept on {}", n(*nights, "night", "nights")),
            "The snapshot taken before is on its Doctor tab, to go back to.".into(),
            Go::Tab(Tab::Doctor),
        ),
        Chore::SleepFailed { error } => (
            "Sleeping on the nights left failed".into(),
            format!("{error}. Sleep on the nights left… tries again."),
            Go::Nowhere,
        ),
        Chore::QueuedLore { lines } => (
            format!(
                "{} waiting to be written to the lore",
                n(*lines, "line", "lines")
            ),
            "Do the chores… writes them to their ledgers.".into(),
            Go::Nowhere,
        ),
        Chore::Flushed { lines } => (
            format!("Wrote {} to the lore", n(*lines, "line", "lines")),
            String::new(),
            Go::Nowhere,
        ),
        Chore::FlushFailed { lines, error } => (
            format!(
                "{} could not be written to the lore",
                n(*lines, "line", "lines")
            ),
            format!("{error}. Do the chores… tries again."),
            Go::Nowhere,
        ),
        Chore::Size { bytes } => (
            format!("{} of memory", text::megabytes(*bytes)),
            String::new(),
            Go::Nowhere,
        ),
        Chore::FreeSpace { bytes } => (
            format!("{} of free space in its database", text::megabytes(*bytes)),
            "Do the chores… gives it back.".into(),
            Go::Nowhere,
        ),
        Chore::Compacted { before, after } => (
            format!(
                "Compacted its database from {} to {}",
                text::megabytes(*before),
                text::megabytes(*after)
            ),
            String::new(),
            Go::Nowhere,
        ),
        Chore::LoreLint { problem } => ("The lore's lint".into(), problem.clone(), Go::Lore(None)),
        Chore::Repeated {
            entry,
            name,
            line,
            earlier,
        } => (
            format!("{name} repeats itself in {entry}"),
            format!(
                "Line [{line}] repeats {name}'s own [{earlier}]. Strike the repeats… strikes it."
            ),
            Go::Lore(Some(entry.clone())),
        ),
        Chore::StruckRepeats { lines } => (
            format!(
                "Struck {} that repeated their writer's own",
                n(*lines, "line", "lines")
            ),
            "Each stays in its ledger with your strike after it.".into(),
            Go::Nowhere,
        ),
        Chore::Stub { entry } => (
            format!("{entry} is a stub"),
            "A companion started it and nobody wrote it. Open it on the Lore page to write it."
                .into(),
            Go::Lore(Some(entry.clone())),
        ),
        Chore::DigestDue { entry, lines } => (
            format!(
                "{entry} has {} since its digest",
                n(*lines, "line", "lines")
            ),
            "Write it a new digest on the Lore page.".into(),
            Go::Lore(Some(entry.clone())),
        ),
        Chore::Strangers { entry, name, lines } => (
            format!("{} in {entry} by {name}", n(*lines, "line", "lines")),
            format!("{name} is not on this machine."),
            Go::Lore(Some(entry.clone())),
        ),
    };
    (title, says, go)
}

pub fn page(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let page = page_of(s);
    let head = col()
        .key("tidy-head")
        .w_full()
        .pt(20.0)
        .gap(2.0)
        .window_drag()
        .child(jfalava_ui_rune::label(k, page.machine.clone()))
        .child(super::parts::title(k, "Tidy"));
    let dismissed = |s: &mut App| {
        if let Some(page) = s.tidy.as_mut() {
            page.status = Repair::Idle;
        }
    };
    let body = col()
        .key("tidy-body")
        .w_full()
        .gap(24.0)
        .child(model(s, page, k))
        .child(report(s, page, k, layer));
    col()
        .key("tidy-page")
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
            actions::cancel_tidy,
        ))
        .child(scroll("tidy", body))
}

/// The embedding model config.toml names, whether its files are here, and Download.
fn model(s: &App, page: &TidyPage, k: &Kit) -> El {
    let data = s.machine(&page.machine).map(|m| &m.model);
    let title = "The embedding model";
    let row = match (
        data.and_then(|d| d.value.as_ref()),
        data.and_then(|d| d.error.as_ref()),
    ) {
        (Some(m), _) => {
            let missing = m.missing.len();
            let here = if missing == 0 {
                format!("Its files are in {}.", m.dir)
            } else {
                format!(
                    "{missing} of its files {} not in {}: {}. No companion opens without them.",
                    if missing == 1 { "is" } else { "are" },
                    m.dir,
                    m.missing.join(", ")
                )
            };
            let button = if missing == 0 {
                Button::new("Check its files").variant(ButtonVariant::Outline)
            } else {
                Button::new("Download").variant(ButtonVariant::Contrast)
            };
            let mut setting = m.setting.clone();
            if let Some(first) = setting.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            SettingsRow::new(format!("{setting}: {}", m.model))
                .description(format!(
                    "The model config.toml names, which every companion here embeds its \
                     memories with. {here}"
                ))
                .control(
                    button
                        .disabled(page.busy())
                        .on_press(actions::download)
                        .build(k)
                        .key("download"),
                )
        }
        (None, Some(error)) => {
            SettingsRow::new(title).description(format!("It could not be read: {error}"))
        }
        (None, None) => SettingsRow::new(title).description("Reading…"),
    };
    col()
        .key("tidy-model")
        .w_full()
        .gap(8.0)
        .child(SettingsGroup::titled(title).row(row).build(k))
        .child(meta(
            k,
            format!(
                "To use the other model, change `[embedding] model` in config.toml on {}; \
                 Do the chores… then rebuilds every companion's vectors with it.",
                page.machine
            ),
        ))
}

/// The companions the picker offers: every one listed with an ID.
fn companions(s: &App, machine: &str) -> Vec<(Uuid, String)> {
    s.machine(machine)
        .and_then(|m| m.companions.value.as_ref())
        .into_iter()
        .flatten()
        .filter_map(|l| Some((l.id?, l.name.clone()?)))
        .collect()
}

/// The picker, the three buttons and the report.
fn report(s: &App, page: &TidyPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let choices = companions(s, &page.machine);
    let mut labels = vec![EVERY.to_owned()];
    labels.extend(choices.iter().map(|(_, name)| name.clone()));
    let current = page
        .companion
        .and_then(|c| choices.iter().find(|(id, _)| *id == c))
        .map_or(EVERY, |(_, name)| name.as_str());
    let machine = page.machine.clone();
    let picker = Select::new("tidy-companion", &labels)
        .label("Report on")
        .width(240.0)
        .current(Some(current))
        .open(s.menu == Some("tidy-companion"))
        .on_toggle(|s: &mut App| {
            s.menu = if s.menu == Some("tidy-companion") {
                None
            } else {
                Some("tidy-companion")
            }
        })
        .on_close(|s: &mut App| s.menu = None)
        .on_choose(move |s: &mut App, v: &str, _| {
            let id = companions(s, &machine)
                .into_iter()
                .find(|(_, name)| name == v)
                .map(|(id, _)| id);
            actions::set_tidy_companion(s, id);
        })
        .build(k, layer);
    let button = |title: &str, chores: Chores, key: &str| {
        Button::new(title)
            .variant(ButtonVariant::Outline)
            .disabled(!page.offers(chores))
            .on_press(move |s: &mut App| actions::ask_chores(s, chores))
            .build(k)
            .key(key.to_owned())
    };
    let bar = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(picker)
        .child(rune::el().grow(1.0))
        .child(button("Do the chores…", Chores::Apply, "ask-apply"))
        .child(button(
            "Sleep on the nights left…",
            Chores::Sleep,
            "ask-sleep",
        ))
        .child(button("Strike the repeats…", Chores::Strike, "ask-strike"));
    let c = col().key("tidy-report").w_full().gap(12.0).child(bar);
    match (&page.report.value, &page.report.error) {
        (Some(report), _) => c.children(sections(s, page, report, k)),
        (None, Some(error)) => {
            c.child(nothing(k, format!("The report could not be read: {error}")))
        }
        (None, None) => c.child(
            row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().size(12.0).build(k))
                .child(meta(k, looking(s, page))),
        ),
    }
}

/// What the report being read is looking at now.
fn looking(s: &App, page: &TidyPage) -> String {
    page.report
        .loading
        .and_then(|id| {
            let client = s.machine(&page.machine)?.client.as_ref()?;
            Some(client.pending(id)?.progress.as_ref()?.message.clone())
        })
        .map_or_else(|| "Looking…".into(), |m| format!("{m}…"))
}

fn sections(s: &App, page: &TidyPage, report: &TidyReport, k: &Kit) -> Vec<El> {
    let model_missing = s.machine(&page.machine).is_some_and(|m| m.model_missing());
    let mut out = Vec::new();
    // A stopped run did not look at everything: its count is no all-clear.
    out.push(match (report.stopped, report.left) {
        (true, left) => notice(
            k,
            Tone::Warning,
            format!(
                "Stopped partway: this is only what it got to{}, and the chores done before it \
                 stopped stay done. Refresh looks at everything again.",
                match left {
                    0 => String::new(),
                    n => format!(", where {} left", text::plural(n, "chore is", "chores are")),
                }
            ),
        )
        .key("tidy-stopped"),
        (false, 0) => {
            let place = page
                .companion
                .and_then(|c| {
                    companions(s, &page.machine)
                        .into_iter()
                        .find(|(id, _)| *id == c)
                })
                .map_or_else(
                    || format!("on {}", page.machine),
                    |(_, name)| format!("for {name}"),
                );
            notice(k, Tone::Success, format!("Nothing is left to do {place}.")).key("tidy-clean")
        }
        (false, n) => {
            meta(k, format!("{} left.", text::plural(n, "chore", "chores"))).key("tidy-left")
        }
    });
    for (i, section) in report.sections.iter().enumerate() {
        if section.chores.is_empty() {
            continue;
        }
        let key = match &section.head {
            TidyHead::Companion { id, name, .. } => Some((
                CompanionKey {
                    machine: page.machine.clone(),
                    companion: *id,
                },
                name.clone(),
            )),
            _ => None,
        };
        let lore = matches!(section.head, TidyHead::Lore { .. });
        let rows = section.chores.iter().enumerate().map(|(j, chore)| {
            let (title, says, go) = worded(chore, model_missing);
            let (word, tone) = match chore.state() {
                ChoreState::Left => ("to do", Tone::Warning),
                ChoreState::Done => ("done", Tone::Success),
                ChoreState::Note => ("note", Tone::Subtle),
            };
            let go = go_button(k, page, go, key.as_ref(), lore, (i, j));
            let mut r = SettingsRow::new(title)
                .control(
                    row()
                        .gap(8.0)
                        .center_y()
                        .children(go)
                        .child(mark(k, word, tone)),
                )
                .key(format!("chore/{i}/{j}"));
            if !says.is_empty() {
                r = r.description(says);
            }
            r
        });
        out.push(
            SettingsGroup::titled(whose(&section.head))
                .rows(rows)
                .build(k)
                .key(format!("tidy-section/{i}")),
        );
    }
    out
}

/// The button that goes where a chore is settled: a tab of its companion,
/// or the Lore page.
fn go_button(
    k: &Kit,
    page: &TidyPage,
    go: Go,
    companion: Option<&(CompanionKey, String)>,
    lore: bool,
    at: (usize, usize),
) -> Option<El> {
    let small = |title: &str| {
        Button::new(title)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
    };
    let key = format!("go/{}/{}", at.0, at.1);
    let to_tab = |title: &str, tab: Tab, unsaid: bool| {
        let (key, name) = companion?.clone();
        Some(small(title).on_press(move |s: &mut App| {
            actions::go_to_companion(s, key.clone(), name.clone(), tab, unsaid)
        }))
    };
    let button = match go {
        Go::Nowhere => None,
        Go::Tab(tab) => to_tab(&format!("{} tab", tab.label()), tab, false),
        Go::Unsaid => to_tab("Memories", Tab::Memories, true),
        Go::Lore(entry) if lore => {
            let machine = page.machine.clone();
            Some(small("Lore page").on_press(move |s: &mut App| {
                actions::go_to_lore(s, machine.clone(), entry.clone())
            }))
        }
        Go::Lore(_) => None,
    };
    Some(button?.build(k).key(key))
}
