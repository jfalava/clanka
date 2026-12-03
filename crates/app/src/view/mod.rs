//! The window: machines and their companions in the sidebar, and for the one
//! picked, its tabs. Each tab is a module of its own; `dialogs.rs` asks
//! before a repair and adds machines.

mod dialogs;
mod doctor;
mod lists;
mod memories;
mod overview;
pub mod parts;
pub mod settings;

use crate::actions;
use crate::machines::THIS_MAC;
use crate::state::{App, CompanionKey, Link, Machine, Open, Repair, Selected, Tab};
use crate::text;
use crate::update::{Checked, Update};
use clanka_protocol::model::{Listed, Session};
use jfalava_ui_rune::{Callout, SERIF, Tabs, Tone, UpdateBadge, UpdateState, code, display};
use parts::{dot, meta, nothing, notice, para};
use rune::{Color, Cx, El, TextStyle, col, row, text as label};
use rune_kit::shell::{SidebarToggle, SplitView};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, IconButton, IconButtonVariant, Kit, Sidebar,
    SidebarRow, SidebarSection, Spinner, Switch, Toolbar, glyphs,
};

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let k = jfalava_ui_rune::kit(s.dark(cx.system_dark()));
    let mut layer = Vec::new();
    let main = match &s.selected {
        Some(Selected::Companion(_)) if s.open.is_some() => {
            companion(s, s.open.as_ref().expect("checked"), k, &mut layer)
        }
        Some(Selected::Machine(name)) => match s.machine(name) {
            Some(m) => machine_page(s, m, k),
            None => welcome(k),
        },
        _ => welcome(k),
    };
    dialogs::confirm(s, k, &mut layer);
    dialogs::add_machine(s, k, &mut layer, false);
    update_details(s, k, &mut layer);
    update_checked(s, k, &mut layer);
    layer.extend(update_badge(s, k, cx.is_reduced_motion()));
    let body = SplitView::new(main)
        .sidebar(&s.sidebar, |s: &mut App| &mut s.sidebar, sidebar(s, k))
        .toolbar(toolbar(s, k))
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .toolbar_in_panel()
        .sidebar_toggle(SidebarToggle::new().in_header())
        .reduced_motion(cx.is_reduced_motion())
        .build(k);
    rune_kit::root(body, layer)
}

// THE UPDATE BADGE

/// A newer release, the upgrade to it, or how that went, as a pill in the
/// window's bottom right.
fn update_badge(s: &App, k: &Kit, reduced_motion: bool) -> Option<El> {
    let state = match s.update.as_ref()? {
        Update::Available(latest) => UpdateState::Available {
            version: latest.clone(),
        },
        // `clanka upgrade` reports no progress to the app yet, so a spinner.
        Update::Updating(_) => UpdateState::Installing,
        Update::Done(latest) => UpdateState::Done {
            version: latest.clone(),
        },
        Update::Failed { .. } => UpdateState::Failed,
    };
    let mut badge = UpdateBadge::new("update", state)
        .app("clanka")
        // Updating restarts the gateway only where the Hermes plugin is.
        .help(s.hermes.then_some("This will restart Hermes' gateway"))
        // 16 points inside the panel SplitView insets 8 from the window.
        .inset(24.0)
        .reduced_motion(reduced_motion)
        .on_update(|s: &mut App, _| crate::update::start(s))
        .on_relaunch(crate::update::relaunch)
        .on_details(|s: &mut App, _| s.update_details = true)
        .on_close(|s: &mut App, _| s.update = None);
    if let Some(Update::Updating(latest)) = &s.update {
        badge = badge.title(format!("Updating to {latest}…"));
    }
    Some(badge.build(k))
}

/// What Check for Updates… found when there was nothing to offer.
fn update_checked(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let (title, description) = match &s.checked {
        None => return,
        Some(Checked::Latest) => (
            "clanka is up to date".to_owned(),
            format!("{} is the latest release.", env!("CARGO_PKG_VERSION")),
        ),
        Some(Checked::Failed(why)) => ("Could not check for updates".to_owned(), why.clone()),
    };
    let close = |s: &mut App| s.checked = None;
    Dialog::new("update-checked", title)
        .description(description)
        .width(420.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(close)
        .child(
            row().w_full().padding(16.0).pt(0.0).justify_end().child(
                Button::new("OK")
                    .on_press(close)
                    .build(k)
                    .key("update-checked-close"),
            ),
        )
        .build(k, layer);
}

/// A failed update's Details: the last lines `clanka upgrade` wrote.
fn update_details(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(Update::Failed { latest, why }) = &s.update else {
        return;
    };
    if !s.update_details {
        return;
    }
    let close = |s: &mut App| s.update_details = false;
    Dialog::new("update-details", "The update failed")
        .description(format!(
            "clanka upgrade did not install {latest}. The last lines it wrote:"
        ))
        .width(560.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(close)
        .child(
            col()
                .w_full()
                .padding(16.0)
                .pt(0.0)
                .gap(12.0)
                .child(code(k, why.clone()).key("update-why"))
                .child(
                    row().w_full().justify_end().child(
                        Button::new("Close")
                            .on_press(close)
                            .build(k)
                            .key("update-details-close"),
                    ),
                ),
        )
        .build(k, layer);
}

// THE SIDEBAR

/// A machine's state in a word or two, and the colour of its dot. What went wrong in full is
/// on the machine's page and in Settings' Machines.
pub(super) fn link_word(m: &Machine, k: &Kit) -> (String, Color) {
    match &m.link {
        Link::Idle => ("not connected".into(), k.c.text_faint),
        Link::Connecting => ("connecting…".into(), k.c.text_faint),
        Link::Connected(g) => (format!("clanka {}", g.clanka), k.c.success.fg),
        Link::Failed(why) if why.contains("too old for the app") => {
            ("clanka too old".into(), k.c.warning.fg)
        }
        Link::Failed(why) if why.starts_with("The connection to clanka rpc closed") => {
            ("connection closed".into(), k.c.danger.fg)
        }
        Link::Failed(_) => ("can't reach".into(), k.c.danger.fg),
        Link::Mismatch(_) => ("other protocol".into(), k.c.warning.fg),
    }
}

fn companion_row(s: &App, m: &Machine, listed: &Listed, k: &Kit) -> El {
    let (Some(id), Some(name)) = (listed.id, listed.name.clone()) else {
        let file = listed
            .soul
            .rsplit('/')
            .next()
            .unwrap_or(&listed.soul)
            .to_owned();
        let why = listed
            .error
            .clone()
            .unwrap_or_else(|| "This soul.md does not load.".into());
        return SidebarRow::new(file)
            .subtitle(why)
            .subtitle_color(k.c.danger.fg)
            .select_only()
            .build(k)
            .key(format!("soul/{}/{}", m.name, listed.soul));
    };
    let key = CompanionKey {
        machine: m.name.clone(),
        companion: id,
    };
    let selected = matches!(&s.selected, Some(Selected::Companion(k)) if *k == key);
    let detail = listed
        .db_bytes
        .map_or("never opened".into(), text::megabytes);
    // Companions by name in the brand's serif, as their pages head them.
    let mut row = SidebarRow::new(name.clone())
        .title_style(
            TextStyle {
                weight: 600.0,
                ..k.ty.ui
            }
            .family(SERIF),
        )
        .detail(detail)
        .selected(selected);
    if s.doctor.contains(&key) {
        row = row.badge("doctor");
    }
    let row_key = format!("companion/{}/{id}", m.name);
    row.on_select(move |s: &mut App, _| actions::select_companion(s, key.clone(), name.clone()))
        .build(k)
        .key(row_key)
}

fn sidebar(s: &App, k: &Kit) -> El {
    let mut sb = Sidebar::new().label("Machines");
    for m in &s.machines {
        let (word, ink) = link_word(m, k);
        let name = m.name.clone();
        let selected = matches!(&s.selected, Some(Selected::Machine(n)) if *n == m.name);
        let mut status = SidebarRow::new(word)
            .avatar(row().w(16.0).h(16.0).center().child(dot(ink)))
            .selected(selected)
            .title_style(k.ty.small);
        if matches!(m.link, Link::Connecting) {
            status = status.trailing(Spinner::new().size(12.0).build(k));
        }
        let status = status
            .on_select(move |s: &mut App, _| actions::select_machine(s, &name))
            .build(k)
            .key(format!("machine-status/{}", m.name));
        let companions = m
            .companions
            .value
            .iter()
            .flatten()
            .map(|l| companion_row(s, m, l, k));
        let mut section = SidebarSection::new(m.name.clone())
            .key(format!("machine/{}", m.name))
            .row(status)
            .rows(companions);
        if m.remote {
            let name = m.name.clone();
            section = section.action(
                IconButton::new(&glyphs::MINUS)
                    .variant(IconButtonVariant::GhostMuted)
                    .control_size(ControlSize::Small)
                    .label(format!("Remove {}", m.name))
                    .on_press(move |s: &mut App| actions::remove_machine(s, &name))
                    .build(k)
                    .key(format!("remove/{}", m.name)),
            );
        }
        sb = sb.section(section);
    }
    sb.footer(
        col()
            .w_full()
            .child(
                SidebarRow::new("Add a machine…")
                    .icon(&glyphs::PLUS)
                    .on_select(|s: &mut App, _| actions::begin_adding(s, false))
                    .build(k)
                    .key("add-machine"),
            )
            .child(
                SidebarRow::new("Settings")
                    .icon(&parts::GEAR)
                    .detail("⌘,")
                    .on_select(|s: &mut App, tx| actions::open_settings(s, tx, None))
                    .build(k)
                    .key("open-settings"),
            ),
    )
    .build(k)
}

// THE TOOLBAR

/// The page heads itself with its big title, so the toolbar has none.
fn toolbar(s: &App, k: &Kit) -> Toolbar {
    let mut bar = Toolbar::new();
    if let (Some(Selected::Companion(_)), Some(_)) = (&s.selected, &s.open) {
        // On a filled pill, so the switch's track shows off as well as on.
        bar = bar.trailing(
            row()
                .h(28.0)
                .pl(10.0)
                .pr(6.0)
                .gap(8.0)
                .center_y()
                .radius(14.0)
                .fill(k.c.layer_02)
                .child(
                    label("Doctor")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .a11y_hidden(),
                )
                .child(
                    Switch::new(s.doctor_on())
                        .label("Doctor")
                        .hide_label()
                        .standard()
                        .on_toggle(actions::toggle_doctor)
                        .build(k)
                        .key("doctor-switch"),
                ),
        );
    }
    bar.trailing(
        Button::new("Refresh")
            .variant(ButtonVariant::Ghost)
            .on_press(actions::refresh)
            .build(k)
            .key("refresh"),
    )
}

// PAGES

fn page(content: El) -> El {
    col()
        .key("page")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(20.0)
        .gap(16.0)
        .child(content)
}

fn welcome(k: &Kit) -> El {
    page(nothing(
        k,
        "Choose a companion in the sidebar. This Mac's are listed first; add another machine \
         to reach its companions over SSH.",
    ))
}

fn machine_page(s: &App, m: &Machine, k: &Kit) -> El {
    let mut c = col()
        .w_full()
        .gap(12.0)
        .child(
            col()
                .gap(2.0)
                .child(jfalava_ui_rune::label(
                    k,
                    if m.remote { "Machine" } else { "This Mac" },
                ))
                .child(display(k, m.name.clone()).key("machine-name")),
        )
        .child(meta(
            k,
            if m.remote {
                format!("Reached over `ssh {}`.", m.name)
            } else {
                "This Mac's own companions, from the clanka the app found here.".into()
            },
        ));
    c = match &m.link {
        Link::Idle => c.child(nothing(k, "Not connected.")),
        Link::Connecting => c.child(
            row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().build(k))
                .child(para(k, "Connecting: waiting for clanka rpc to say hello.")),
        ),
        Link::Connected(g) => c.child(para(
            k,
            format!(
                "Connected to clanka {} on {} {}. {} companions.",
                g.clanka,
                g.os,
                g.arch,
                m.companions.value.as_ref().map_or(0, Vec::len)
            ),
        )),
        // A failure with advice has it first, then what the process said.
        Link::Failed(why) => match why.split_once("\n\n") {
            Some((advice, said)) => c
                .child(notice(k, Tone::Danger, advice).key("advice"))
                .child(code(k, said).key("failure")),
            None => c
                .child(notice(
                    k,
                    Tone::Danger,
                    "This machine could not be reached.",
                ))
                .child(code(k, why.clone()).key("failure")),
        },
        Link::Mismatch(why) => c
            .child(notice(
                k,
                Tone::Warning,
                "The app and this machine's clanka speak different protocols.",
            ))
            .child(para(k, why.clone()).key("mismatch")),
    };
    if let Some(error) = &m.companions.error {
        c = c.child(notice(
            k,
            Tone::Warning,
            format!("The companions could not be listed: {error}"),
        ));
    }
    let mut actions_row = row().gap(8.0);
    if s.live && !matches!(m.link, Link::Connected(_) | Link::Connecting) {
        let name = m.name.clone();
        actions_row = actions_row.child(
            Button::new("Connect again")
                .on_press(move |s: &mut App| actions::connect(s, &name))
                .build(k)
                .key("reconnect"),
        );
    }
    if m.remote {
        let name = m.name.clone();
        actions_row = actions_row.child(
            Button::new(format!("Remove {}", m.name))
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut App| actions::remove_machine(s, &name))
                .build(k)
                .key("remove-machine"),
        );
    }
    if m.name == THIS_MAC {
        c = c.child(meta(
            k,
            "The app runs $CLANKA_BIN, a clanka beside the app, ~/.local/bin/clanka or the \
             first on the PATH, in that order.",
        ));
    }
    page(c.child(actions_row))
}

// THE COMPANION

const SESSION: [(Session, &str); 3] = [
    (Session::Dream, "in a dream"),
    (Session::Conversation, "in a conversation"),
    (Session::None, "no conversation open"),
];

/// The progress `clanka rpc` sent about a request for this companion still running.
fn progress(s: &App, open: &Open) -> Option<String> {
    let client = s.machine(&open.key.machine)?.client.as_ref()?;
    client
        .all_pending()
        .filter_map(|(id, p)| Some((id, p.progress.clone()?)))
        .max_by_key(|(id, _)| *id)
        .map(|(_, message)| message)
}

fn header(s: &App, open: &Open, k: &Kit) -> El {
    let mut c = col()
        .w_full()
        .gap(2.0)
        .child(jfalava_ui_rune::label(k, open.key.machine.clone()))
        .child(display(k, open.name.clone()).key("companion-name"));
    if let Some(o) = &open.overview.value {
        let session = SESSION
            .iter()
            .find(|(s, _)| *s == o.session)
            .map_or("", |(_, w)| *w);
        let nights = match o.nights_waiting {
            0 => String::new(),
            1 => " · 1 night waits to be slept on".into(),
            n => format!(" · {n} nights wait to be slept on"),
        };
        let home = std::env::var("HOME").unwrap_or_default();
        let soul = match o.soul.strip_prefix(&home) {
            Some(rest) if !home.is_empty() => format!("~{rest}"),
            _ => o.soul.clone(),
        };
        c = c
            .child(meta(k, format!("{session}{nights}")).mt(4.0))
            .child(
                label(soul)
                    .font(k.ty.caption().mono())
                    .color(k.c.text_faint)
                    .truncate(),
            );
    }
    if let Some(message) = progress(s, open) {
        c = c.child(
            row()
                .key("progress")
                .gap(8.0)
                .center_y()
                .child(Spinner::new().size(12.0).build(k))
                .child(meta(k, message)),
        );
    }
    c
}

fn notices(s: &App, open: &Open, k: &Kit) -> Vec<El> {
    let Some(o) = &open.overview.value else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if o.frozen {
        let mut n = row().w_full().gap(12.0).center_y().child(
            notice(
                k,
                Tone::Warning,
                if s.doctor_on() {
                    "Frozen by the doctor: nothing writes to this memory until you unfreeze."
                } else {
                    "Frozen by the doctor: nothing writes to this memory until `clanka doctor \
                     unfreeze`."
                },
            )
            .grow(1.0)
            .shrink(),
        );
        if s.doctor_on() {
            n = n.child(
                Button::new("Unfreeze")
                    .variant(ButtonVariant::Outline)
                    .disabled(open.repairing())
                    .on_press(|s: &mut App| actions::freeze(s, false))
                    .build(k)
                    .key("notice-unfreeze"),
            );
        }
        out.push(n);
    }
    if o.persona_changed {
        out.push(notice(
            k,
            Tone::Warning,
            "The persona in its soul.md changed since these memories were written. Nothing talks \
             to it until you settle that with `clanka soul continue`, `update` or `fork`.",
        ));
    }
    if o.archived {
        out.push(notice(
            k,
            Tone::Neutral,
            "Archived by a fork: this memory is kept as it was and nothing writes to it.",
        ));
    }
    out
}

/// The repair at work, or how the last one went.
fn repair_status(open: &Open, k: &Kit) -> Option<El> {
    let dismiss = || {
        Button::new("Dismiss")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut App| {
                if let Some(open) = s.open.as_mut() {
                    open.repair = Repair::Idle;
                }
            })
            .build(k)
            .key("dismiss-repair")
    };
    let boxed = |tone, body: El, action: Option<El>| {
        Callout::new(tone).build(k).key("repair-status").child(
            row()
                .w_full()
                .gap(12.0)
                .items_start()
                .child(body.grow(1.0).shrink())
                .children(action),
        )
    };
    match &open.repair {
        Repair::Idle => None,
        Repair::Running {
            label: what,
            cancellable,
            ..
        } => {
            let cancel = cancellable.then(|| {
                Button::new("Cancel")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(actions::cancel_repair)
                    .build(k)
                    .key("cancel-repair")
            });
            let body = row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().size(12.0).build(k))
                .child(para(k, format!("{what}…")));
            Some(boxed(Tone::Neutral, body, cancel))
        }
        Repair::Done { summary, notes } => {
            let body = col()
                .gap(4.0)
                .child(para(k, summary.clone()))
                .children(notes.iter().map(|n| meta(k, n.clone())));
            Some(boxed(Tone::Neutral, body, Some(dismiss())))
        }
        Repair::Failed(why) => {
            let body = col()
                .gap(4.0)
                .child(
                    para(k, "The repair did not go through")
                        .font(k.ty.ui_medium)
                        .color(k.c.danger.fg),
                )
                .child(para(k, why.clone()));
            Some(boxed(Tone::Danger, body, Some(dismiss())))
        }
    }
}

fn companion(s: &App, open: &Open, k: &Kit, layer: &mut Vec<El>) -> El {
    let labels: Vec<&str> = Tab::ALL.iter().map(|t| t.label()).collect();
    let current = Tab::ALL.iter().position(|t| *t == s.tab).unwrap_or(0);
    let tabs = Tabs::new("tabs")
        .label("Views")
        .tabs(labels)
        .selected(current)
        .on_select(|s: &mut App, i, _| actions::show_tab(s, Tab::ALL[i]))
        .build(k);
    let content = if let Some(error) = &open.overview.error {
        parts::scroll(
            "tab-error",
            col().w_full().child(notice(
                k,
                Tone::Danger,
                format!("This companion could not be opened: {error}"),
            )),
        )
    } else {
        match s.tab {
            Tab::Overview => overview::tab(open, k),
            Tab::Memories => memories::tab(s, open, k, layer),
            Tab::Recall => lists::recall(s, open, k),
            Tab::Log => lists::log(s, open, k, layer),
            Tab::Doctor => doctor::tab(s, open, k),
        }
    };
    let mut c = col()
        .key("companion")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(20.0)
        .pb(0.0)
        .gap(12.0)
        .child(header(s, open, k))
        .children(notices(s, open, k));
    if let Some(status) = repair_status(open, k) {
        c = c.child(status);
    }
    c.child(tabs).child(
        col()
            .key("tab")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(content),
    )
}
