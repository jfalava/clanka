//! The window: machines and their companions in the sidebar, and for the one
//! picked, its tabs. Each tab is a module of its own; `dialogs.rs` asks
//! before a repair and adds machines.

mod companions;
mod dialogs;
mod doctor;
mod lists;
mod lore;
mod memories;
mod overview;
pub mod parts;
pub mod settings;
mod soul;
mod tidy;
mod toolbox;

use crate::actions;
use crate::state::{App, CompanionKey, Link, Machine, Open, Repair, Selected, Tab};
use crate::text;
use crate::update::{Checked, Step, Update};
use clanka_protocol::model::{Listed, Session};
use jfalava_ui_rune::{
    Callout, KbdGroup, KbdSize, SERIF, Tabs, Tone, UpdateBadge, UpdateState, code, display,
};
use parts::{dot, meta, nothing, notice, para};
use rune::{Color, Cx, El, TextStyle, col, row, text as label};
use rune_kit::shell::SplitView;
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, IconButton, IconButtonVariant, Kit,
    Progress as Bar, Sidebar, SidebarRow, Spinner, Switch, Toolbar, glyphs,
};

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let k = jfalava_ui_rune::kit(s.dark(cx.system_dark()));
    // Settings' Size, on every run, as Rune asks.
    cx.zoom(s.prefs.zoom);
    let mut layer = Vec::new();
    let main = match &s.selected {
        Some(Selected::Companion(_)) if s.open.is_some() => {
            companion(s, s.open.as_ref().expect("checked"), k, &mut layer)
        }
        Some(Selected::Lore(_)) if s.lore.is_some() => {
            // The table and an entry's 420-point pane side by side need this
            // much beside the sidebar.
            let sidebar = if s.sidebar.is_open() {
                s.sidebar.width()
            } else {
                0.0
            };
            lore::page(s, k, cx.window_size().0 - sidebar >= 820.0)
        }
        Some(Selected::Tidy(_)) if s.tidy.is_some() => tidy::page(s, k, &mut layer),
        Some(Selected::Toolbox) => toolbox::page(s, k, &mut layer),
        _ => welcome(k),
    };
    // A closed sidebar's toggle floats in the bottom left: the page ends above it.
    let main = if s.sidebar.is_open() {
        main
    } else {
        main.pb(parts::FILLED + 2.0 * parts::CORNER)
    };
    dialogs::confirm(s, k, &mut layer);
    dialogs::lore_confirm(s, k, &mut layer);
    dialogs::tidy_confirm(s, k, &mut layer);
    dialogs::gateway(s, k, &mut layer);
    dialogs::draft(s, k, &mut layer);
    companions::new_companion(s, k, &mut layer);
    companions::export(s, k, &mut layer);
    companions::moving(s, k, &mut layer);
    companions::import(s, k, &mut layer);
    dialogs::guide(s, k, &mut layer);
    update_details(s, k, &mut layer);
    update_checked(s, k, &mut layer);
    layer.extend(update_badge(s, k, cx.is_reduced_motion()));
    // A closed sidebar's toggle, in the bottom left where the open one's footer has it.
    if !s.sidebar.is_open() {
        layer.push(
            parts::filled(
                k,
                &rune_kit::shell::SIDEBAR,
                None,
                "Show sidebar (⌘B)",
                None,
                |s: &mut App, _| s.sidebar.toggle(),
            )
            .key("show-sidebar")
            // parts::CORNER inside the panel, which SplitView insets 8 from the window.
            .pin(
                Some(8.0 + parts::CORNER),
                None,
                None,
                Some(8.0 + parts::CORNER),
            ),
        );
    }
    let side = sidebar(s, k, &mut layer);
    let body = SplitView::new(main)
        .sidebar(&s.sidebar, |s: &mut App| &mut s.sidebar, side)
        .toolbar(toolbar(s, k))
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .toolbar_in_panel()
        // The toggle is the app's own: in the sidebar's footer, or in the bottom left.
        .hide_sidebar_toggle()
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
        // `clanka upgrade` reports steps, not a percentage, so a spinner.
        Update::Updating { .. } => UpdateState::Installing,
        Update::Done { latest, .. } => UpdateState::Done {
            version: latest.clone(),
        },
        Update::Failed { .. } => UpdateState::Failed,
    };
    let note = match s.update.as_ref()? {
        Update::Done {
            note: Some(note), ..
        } => Some(format!(
            "Updated, but clanka upgrade did not finish everything after the install:\n{note}"
        )),
        Update::Done { note: None, .. } => None,
        // Updating restarts the gateway only where the Hermes plugin is.
        _ => s
            .hermes
            .then(|| "This will restart Hermes' gateway".to_owned()),
    };
    let mut badge = UpdateBadge::new("update", state)
        .app("clanka")
        .help(note.as_deref())
        // 16 points inside the panel SplitView insets 8 from the window.
        .inset(24.0)
        .reduced_motion(reduced_motion)
        .on_update(|s: &mut App, _| crate::update::start(s))
        .on_relaunch(crate::update::relaunch)
        .on_details(|s: &mut App, _| s.update_details = true)
        .on_close(|s: &mut App, _| s.update = None);
    if let Some(Update::Updating { latest, step }) = &s.update {
        badge = badge.title(match step {
            Step::Installing => format!("Updating to {latest}…"),
            Step::Refreshing => "Refreshing Hermes' profiles…".to_owned(),
            Step::Restarting => "Restarting Hermes' gateway…".to_owned(),
        });
    }
    Some(badge.build(k))
}

/// What Check for Updates… found when there was nothing to offer.
fn update_checked(s: &App, k: &Kit, layer: &mut Vec<El>) {
    // A check from Settings answers in Settings.
    if s.checked_in_settings {
        return;
    }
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

/// A machine's state in a word or two, and the colour of its dot. [`status_line`] says it in a
/// line, and Settings' Machines adds what the process said.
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
        Link::Mismatch(why) if why.contains("newer than this app") => {
            ("app too old".into(), k.c.warning.fg)
        }
        Link::Mismatch(_) => ("clanka too old".into(), k.c.warning.fg),
    }
}

/// What to do about a connection that failed or speaks another protocol, without what the
/// process said, with its commands between backticks.
pub(crate) fn advice(m: &Machine) -> Option<&str> {
    match &m.link {
        Link::Failed(why) | Link::Mismatch(why) => Some(
            why.split_once("\n\n")
                .map_or(why.lines().next().unwrap_or_default(), |(advice, _)| advice),
        ),
        _ => None,
    }
}

/// What a machine's connection is, in one line: the sidebar's tooltip and its row in Settings.
/// A failure gives its advice, without what the process said; Settings shows that below.
pub(crate) fn status_line(m: &Machine, k: &Kit) -> String {
    match &m.link {
        Link::Connected(g) => format!(
            "clanka {} on {} {} · {}",
            g.clanka,
            g.os,
            g.arch,
            crate::text::plural(
                m.companions.value.as_ref().map_or(0, Vec::len),
                "companion",
                "companions"
            )
        ),
        Link::Failed(_) | Link::Mismatch(_) => advice(m).unwrap_or_default().replace('`', ""),
        _ => {
            let mut w = link_word(m, k).0;
            if let Some(first) = w.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            w
        }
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
        .icon(&parts::COMPANION)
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
    // As tall as the footer's buttons.
    row.height(parts::FILLED)
        .on_select(move |s: &mut App, _| actions::select_companion(s, key.clone(), name.clone()))
        .build(k)
        .key(row_key)
}

/// A machine's section header: its status dot and name, which collapse its
/// rows when pressed and say its status on hover, then its actions. `folds`
/// is whether it has rows: without them there is no triangle and no press.
fn machine_header(m: &Machine, k: &Kit, collapsed: bool, folds: bool, actions: Vec<El>) -> El {
    let (_, ink) = link_word(m, k);
    let mut title = row()
        .gap(6.0)
        .center_y()
        .shrink()
        .child(row().w(12.0).h(12.0).center().child(dot(ink)))
        .child(
            label(m.name.clone())
                .font(k.ty.text_xsmall_medium)
                .color(k.c.text_muted)
                .truncate()
                .shrink(),
        );
    if matches!(m.link, Link::Connecting) {
        title = title.child(Spinner::new().size(10.0).build(k));
    }
    if folds {
        let glyph = if collapsed {
            k.glyph.triangle_right
        } else {
            k.glyph.triangle_down
        };
        title = title.child(rune::icon(glyph, 12.0).color(k.c.icon_faint));
    }
    let header = row()
        .key(format!("machine-head/{}", m.name))
        .label(m.name.clone())
        .description(status_line(m, k))
        .w_full()
        .h(28.0)
        .px(8.0)
        .center_y()
        .radius(k.radius.md)
        .child(title.a11y_hidden())
        .child(rune::el().grow(1.0).a11y_hidden())
        .children(actions)
        .help(status_line(m, k));
    if !folds {
        return header;
    }
    let name = m.name.clone();
    let header = header.on_press(move |s: &mut App| actions::toggle_machine(s, &name));
    // Pointer only, as Rune's own section headers: in the list's focus group the
    // arrows step through rows.
    k.interactive(header)
        .role("button")
        .expanded(!collapsed)
        .focusable(false)
}

fn sidebar(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    // One edge for the rows and the footer: parts::CORNER from the window's.
    let mut sb = Sidebar::new().label("Machines").inset(parts::CORNER);
    for m in &s.machines {
        // + adds a companion on a machine that answers; − removes an SSH target.
        let mut buttons = Vec::new();
        if matches!(m.link, Link::Connected(_)) {
            buttons.push(companions::add_menu(s, k, &m.name, layer));
        }
        if m.remote {
            let name = m.name.clone();
            buttons.push(
                IconButton::new(&glyphs::MINUS)
                    .variant(IconButtonVariant::GhostMuted)
                    .control_size(ControlSize::Small)
                    .label(format!("Remove {}", m.name))
                    .on_press(move |s: &mut App| actions::remove_machine(s, &name))
                    .build(k)
                    .key(format!("remove/{}", m.name)),
            );
        }
        let collapsed = s.prefs.collapsed.contains(&m.name);
        // The Lore row comes with a connection; companions may be known without one.
        let folds = matches!(m.link, Link::Connected(_))
            || m.companions.value.as_ref().is_some_and(|c| !c.is_empty());
        let mut section = col()
            .key(format!("machine/{}", m.name))
            .role("group")
            .label(m.name.clone())
            .w_full()
            // Above the header, as a sidebar section's own: inside it the
            // header's + and − would sit below its middle.
            .pt(4.0)
            .gap(2.0)
            .motion(k.motion.disclosure)
            .child(machine_header(m, k, collapsed, folds, buttons));
        if !collapsed {
            // The world's lore on the machine, which its companions share.
            if matches!(m.link, Link::Connected(_)) {
                let name = m.name.clone();
                let selected = matches!(&s.selected, Some(Selected::Lore(l)) if *l == m.name);
                section = section.child(
                    SidebarRow::new("Lore")
                        .icon(&parts::LORE)
                        .title_style(k.ty.ui_medium)
                        .detail("the world")
                        .selected(selected)
                        .height(parts::FILLED)
                        .on_select(move |s: &mut App, _| actions::select_lore(s, name.clone()))
                        .build(k)
                        .key(format!("lore/{}", m.name)),
                );
                // What needs looking after there.
                let name = m.name.clone();
                let selected = matches!(&s.selected, Some(Selected::Tidy(t)) if *t == m.name);
                section = section.child(
                    SidebarRow::new("Tidy")
                        .icon(&parts::TIDY)
                        .title_style(k.ty.ui_medium)
                        .detail("chores")
                        .selected(selected)
                        .height(parts::FILLED)
                        .on_select(move |s: &mut App, _| actions::select_tidy(s, name.clone()))
                        .build(k)
                        .key(format!("tidy/{}", m.name)),
                );
            }
            section = section.children(
                m.companions
                    .value
                    .iter()
                    .flatten()
                    .map(|l| companion_row(s, m, l, k)),
            );
        }
        sb = sb.child(section);
    }
    // Above Settings: the app's own tools, which no one machine owns.
    let toolbox = parts::filled(
        k,
        &parts::TOOLBOX,
        Some("Toolbox"),
        "Toolbox",
        None,
        |s: &mut App, _| actions::open_toolbox(s),
    )
    .w_full()
    .key("open-toolbox");
    // Shown, its button reads as the page it opened, as a selected row does.
    let toolbox = if matches!(s.selected, Some(Selected::Toolbox)) {
        toolbox.fill(k.c.layer_03)
    } else {
        toolbox
    };
    sb.footer(
        // The footer's own padding below is 8; 4 more puts the buttons parts::CORNER from the
        // window's bottom edge, as the inset does from its left.
        col()
            .w_full()
            .gap(4.0)
            .pb(parts::CORNER - 8.0)
            .child(toolbox)
            .child(
                row()
                    .w_full()
                    .gap(4.0)
                    .center_y()
                    .child(
                        parts::filled(
                            k,
                            &parts::GEAR,
                            Some("Settings"),
                            "Settings",
                            Some(KbdGroup::new(["⌘", ","]).size(KbdSize::Small).build(k)),
                            |s: &mut App, tx| actions::open_settings(s, tx, None),
                        )
                        .key("open-settings")
                        .grow(1.0)
                        .shrink(),
                    )
                    .child(
                        parts::filled(
                            k,
                            &rune_kit::shell::SIDEBAR,
                            None,
                            "Hide sidebar (⌘B)",
                            None,
                            |s: &mut App, _| s.sidebar.toggle(),
                        )
                        .key("hide-sidebar"),
                    ),
            ),
    )
    .build(k)
    // Below the rows and around the footer's buttons, the sidebar moves the window.
    .window_drag()
}

// THE TOOLBAR

/// The page heads itself with its big title, so the toolbar has none.
fn toolbar(s: &App, k: &Kit) -> Toolbar {
    let mut bar = Toolbar::new();
    if let (Some(Selected::Companion(_)), Some(_)) = (&s.selected, &s.open) {
        // Any companion's, whether it opens or not.
        bar = bar.trailing(
            parts::filled(
                k,
                &parts::EXPORT,
                Some("Export…"),
                "Export…",
                None,
                |s: &mut App, _| actions::begin_export(s),
            )
            .h(28.0)
            .key("export-open"),
        );
        // On a filled pill, so the switch's track shows off as well as on.
        bar = bar.trailing(
            row()
                .h(28.0)
                .pl(10.0)
                .pr(6.0)
                .gap(8.0)
                .center_y()
                .radius(k.radius.md)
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
    // Filled, like the Doctor pill beside it.
    bar.trailing(
        parts::filled(
            k,
            &parts::REFRESH,
            None,
            "Refresh",
            None,
            |s: &mut App, _| actions::refresh(s),
        )
        .w(28.0)
        .h(28.0)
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
    // Nothing on it takes a press, so all of it moves the window.
    page(nothing(
        k,
        "Choose a companion in the sidebar. This Mac's are listed first; add another machine \
         in Settings › Machines to reach its companions over SSH.",
    ))
    .window_drag()
}

// THE COMPANION

const SESSION: [(Session, &str); 3] = [
    (Session::Dream, "in a dream"),
    (Session::Conversation, "in a conversation"),
    (Session::None, "no conversation open"),
];

/// The progress `clanka rpc` sent about a request for this companion still
/// running, but for the repair's, which its status box shows.
fn progress(s: &App, open: &Open) -> Option<String> {
    let client = s.machine(&open.key.machine)?.client.as_ref()?;
    let repair = match open.repair {
        Repair::Running { id, .. } => Some(id),
        _ => None,
    };
    client
        .all_pending()
        .filter(|(id, _)| Some(*id) != repair)
        .filter_map(|(id, p)| Some((id, p.progress.as_ref()?.message.clone())))
        .max_by_key(|(id, _)| *id)
        .map(|(_, message)| message)
}

fn header(s: &App, open: &Open, k: &Kit) -> El {
    // The page's top padding is the header's, so the window moves from the toolbar down to
    // the tabs.
    let mut c = col()
        .key("companion-head")
        .w_full()
        .pt(20.0)
        .gap(2.0)
        .window_drag()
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
        let mut n = row().w_full().gap(12.0).center_y().child(
            notice(
                k,
                Tone::Warning,
                "The persona in its soul.md changed since these memories were written. Nothing \
                 talks to it until you choose what its memories do: continue, update or fork.",
            )
            .grow(1.0)
            .shrink(),
        );
        if s.tab != Tab::Soul {
            n = n.child(
                Button::new("Choose…")
                    .variant(ButtonVariant::Outline)
                    .on_press(|s: &mut App| actions::show_tab(s, Tab::Soul))
                    .build(k)
                    .key("notice-soul"),
            );
        }
        out.push(n);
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

/// The repair or change at work, or how the last one went; Dismiss puts it away.
fn repair_status(
    repair: &Repair,
    k: &Kit,
    dismissed: fn(&mut App),
    cancel: fn(&mut App),
) -> Option<El> {
    let dismiss = || {
        Button::new("Dismiss")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(dismissed)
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
    match repair {
        Repair::Idle => None,
        Repair::Running {
            label: what,
            cancellable,
            progress,
            ..
        } => {
            let cancel = cancellable.then(|| {
                Button::new("Cancel")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(cancel)
                    .build(k)
                    .key("cancel-repair")
            });
            // A bar when it says how far it is, else a spinner.
            let share = progress.as_ref().and_then(|p| match (p.done, p.total) {
                (Some(done), Some(total)) if total > 0 => {
                    Some((p.message.clone(), (done as f32 / total as f32).min(1.0)))
                }
                _ => None,
            });
            // Cancel on the title's line, so a bar runs the box's width.
            let mut title = row().w_full().gap(8.0).center_y();
            if share.is_none() {
                title = title.child(Spinner::new().size(12.0).build(k));
            }
            let title = title
                .child(para(k, format!("{what}…")).grow(1.0).shrink())
                .children(cancel);
            let mut body = col().w_full().gap(8.0).child(title);
            body = match (share, progress) {
                (Some((message, share)), _) => body.child(
                    Bar::new(Some(share))
                        .label(message)
                        .show_value()
                        .build(k)
                        .key("progress-bar"),
                ),
                (None, Some(p)) => body.child(meta(k, p.message.clone())),
                (None, None) => body,
            };
            Some(boxed(Tone::Neutral, body, None))
        }
        Repair::Done {
            summary,
            notes,
            gateway,
        } => {
            let restart = gateway.then(|| {
                row().mt(4.0).child(
                    Button::new("Restart Hermes' gateway…")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press(actions::ask_gateway)
                        .build(k)
                        .key("ask-gateway"),
                )
            });
            let body = col()
                .gap(4.0)
                .child(para(k, summary.clone()))
                .children(notes.iter().map(|n| parts::note(k, n)))
                .children(restart);
            Some(boxed(Tone::Neutral, body, Some(dismiss())))
        }
        Repair::Failed { title, why } => {
            let body = col()
                .gap(4.0)
                .child(
                    para(k, title.clone())
                        .font(k.ty.ui_medium)
                        .color(k.c.danger.fg),
                )
                .child(para(k, why.clone()));
            Some(boxed(Tone::Danger, body, Some(dismiss())))
        }
    }
}

/// Why the companion did not open, and the way to open it when the app has one:
/// rebuilding its vectors, or downloading the embedding model.
fn unopened(s: &App, open: &Open, error: &str, k: &Kit) -> El {
    let busy = open.repairing();
    let with = |text: String, button: El| {
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(notice(k, Tone::Warning, text).grow(1.0).shrink())
            .child(button)
    };
    let machine = s.machine(&open.key.machine);
    if open.stale_vectors {
        let doctor = s.doctor_on();
        return with(
            format!(
                "{}'s vectors were made by another embedding model than the one config.toml \
                 names, so it does not open. Rebuilding embeds every memory again with the \
                 model named now.{}",
                open.name,
                if doctor {
                    ""
                } else {
                    " It is a repair: turn on Doctor in the toolbar to rebuild them."
                }
            ),
            Button::new("Rebuild vectors…")
                .variant(ButtonVariant::Outline)
                .disabled(busy || !doctor)
                .on_press(actions::ask_reembed)
                .build(k)
                .key("notice-rebuild"),
        )
        .key("stale-vectors");
    }
    if let Some(model) = machine
        .and_then(|m| m.model.value.as_ref())
        .filter(|m| !m.missing.is_empty())
    {
        return with(
            format!(
                "{} does not open without the embedding model, and {} of its files {} not on \
                 {}. Download fetches them.",
                open.name,
                model.missing.len(),
                if model.missing.len() == 1 {
                    "is"
                } else {
                    "are"
                },
                open.key.machine
            ),
            Button::new("Download")
                .variant(ButtonVariant::Outline)
                .disabled(busy)
                .on_press(actions::download_model)
                .build(k)
                .key("notice-download"),
        )
        .key("no-model");
    }
    notice(
        k,
        Tone::Danger,
        format!("This companion could not be opened: {error}"),
    )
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
    // The Soul tab reads the soul.md, not the database: it shows a companion
    // that was never opened, or whose memory does not open.
    let content = if let (Some(error), false) = (&open.overview.error, s.tab == Tab::Soul) {
        parts::scroll(
            "tab-error",
            col().w_full().child(unopened(s, open, error, k)),
        )
    } else {
        match s.tab {
            Tab::Overview => overview::tab(open, k),
            Tab::Memories => memories::tab(s, open, k, layer),
            Tab::Recall => lists::recall(s, open, k),
            Tab::Log => lists::log(s, open, k, layer),
            Tab::Soul => soul::tab(s, open, k),
            Tab::Lore => lore::tab(s, open, k, layer),
            Tab::Doctor => doctor::tab(s, open, k),
        }
    };
    let mut c = col()
        .key("companion")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(20.0)
        .pt(0.0)
        .pb(0.0)
        .gap(12.0)
        .child(header(s, open, k))
        .children(notices(s, open, k));
    let dismissed = |s: &mut App| {
        if let Some(open) = s.open.as_mut() {
            open.repair = Repair::Idle;
        }
    };
    if let Some(status) = repair_status(&open.repair, k, dismissed, actions::cancel_repair) {
        c = c.child(status);
    }
    c.child(tabs).child(
        col()
            // The tabpanel the selected tab names as what it controls.
            .key(format!("tabs-panel-{current}"))
            .role("tabpanel")
            .labelled_by(format!("tabs-tab-{current}"))
            .label(Tab::ALL[current].label())
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(content),
    )
}
