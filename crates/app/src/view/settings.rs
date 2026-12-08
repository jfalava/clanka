//! The Settings window (Clanka › Settings…, ⌘,): the theme and the launch check in General,
//! the machines and their connections in Machines, the version and the links in About. It is a
//! second window on the app's own state, so what it changes shows in the main one at once.

use super::parts::{self, dot, meta};
use super::{dialogs, link_word, status_line};
use crate::actions;
use crate::prefs::ZOOMS;
use crate::prefs::{Appearance, Palette};
use crate::state::{App, Link, Machine, SettingsTab};
use crate::update::Checked;
use jfalava_ui_rune::{KbdGroup, SettingsGroup, SettingsRow, Tabs};
use rune::{Cx, El, SharedWindowSpec, col, row};
use rune_kit::{
    Badge, Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, Menu, MenuItem,
    SegmentedControl, Switch, TextInput, glyphs,
};

use super::parts::SITE;
const SOURCE: &str = "https://github.com/jfalava/clanka";

/// The window, as `actions::open_settings` opens it.
pub fn window() -> SharedWindowSpec<App> {
    SharedWindowSpec::new("settings", "Clanka Settings", (640.0, 600.0), view)
        .min_size((560.0, 420.0))
        // The native titlebar, with its title, as a Mac settings window has.
        .chrome(rune::Chrome {
            full_size_content: false,
            traffic_lights: None,
            drag_regions: false,
        })
        .on_close(|s: &mut App, _| {
            s.settings = None;
            // An answer Settings showed goes with it.
            if std::mem::take(&mut s.checked_in_settings) {
                s.checked = None;
            }
        })
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let k = super::accent::kit(s, cx);
    // Settings' Size, as the main window has it.
    cx.zoom(s.prefs.zoom);
    let mut layer = Vec::new();
    let labels: Vec<&str> = SettingsTab::ALL.iter().map(|t| t.label()).collect();
    let current = SettingsTab::ALL
        .iter()
        .position(|t| *t == s.settings_tab)
        .unwrap_or(0);
    let tabs = Tabs::new("settings-tabs")
        .label("Settings")
        .tabs(labels)
        .selected(current)
        .on_select(|s: &mut App, i, _| s.settings_tab = SettingsTab::ALL[i])
        .build(k);
    let content = match s.settings_tab {
        SettingsTab::General => general(s, k, cx.system_dark(), &mut layer),
        SettingsTab::Machines => machines(s, k, &mut layer),
        SettingsTab::About => about(s, k),
        SettingsTab::Licenses => licenses(s, k),
    };
    let body = col()
        .key("settings")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.c.page)
        .padding(20.0)
        .pb(0.0)
        .gap(20.0)
        .child(tabs)
        .child(
            // The tabpanel the selected tab names as what it controls; each page keeps its
            // own scroll.
            parts::scroll(&format!("settings-tabs-panel-{current}"), content)
                .role("tabpanel")
                .labelled_by(format!("settings-tabs-tab-{current}"))
                .label(SettingsTab::ALL[current].label()),
        );
    rune_kit::root(body, layer)
}

/// A theme's colours in a card: its accent down the side, then a line of it, a paler one and
/// a faint one on the page, in the window's light or dark.
fn swatch(palette: Palette, dark: bool) -> El {
    let token = |name| jfalava_ui_rune::color(dark, name);
    let accent = match palette {
        Palette::Clanka => token("primary"),
        Palette::Plain => token("foreground"),
    };
    let page = token("background");
    let bar = |w: f32, c: rune::Color| rune::el().w(w).h(4.0).radius(2.0).fill(c);
    row()
        .w(40.0)
        .h(26.0)
        .radius(5.0)
        .fill(page)
        .border(1.0, token("border"))
        .child(
            rune::el()
                .w(6.0)
                .h_full()
                .fill(accent)
                .corners([5.0, 0.0, 0.0, 5.0]),
        )
        .child(
            col()
                .gap(3.0)
                .pl(5.0)
                .child(bar(20.0, accent))
                .child(bar(14.0, accent.mix(page, 0.7)))
                .child(bar(24.0, accent.mix(page, 0.9))),
        )
        .center_y()
        .a11y_hidden()
}

fn general(s: &App, k: &Kit, system_dark: bool, layer: &mut Vec<El>) -> El {
    let labels = Appearance::ALL.map(Appearance::label);
    let appearance = SegmentedControl::new(
        &labels,
        Appearance::ALL
            .iter()
            .position(|a| *a == s.prefs.appearance),
    )
    .label("Mode")
    .fit()
    .on_pick(|s: &mut App, i, _| actions::set_appearance(s, Appearance::ALL[i]))
    .build(k)
    .key("appearance");
    let dark = s.dark(system_dark);
    let mut theme = Menu::new("theme-menu")
        .label("Theme")
        .trigger(
            Button::new(s.prefs.palette.label())
                .variant(ButtonVariant::Neutral)
                .leading(swatch(s.prefs.palette, dark))
                .trailing(rune::icon(&glyphs::CHEVRON_DOWN, 12.0).color(k.c.icon_muted))
                .expanded(s.theme_menu)
                .on_press(|s: &mut App| s.theme_menu = !s.theme_menu)
                .build(k)
                .key("theme"),
        )
        .open(s.theme_menu)
        .on_close(|s: &mut App| s.theme_menu = false);
    for palette in Palette::ALL {
        theme = theme.item(
            MenuItem::new(palette.label())
                .key(format!("theme-{}", palette.label().to_lowercase()))
                .lead(swatch(palette, dark))
                .checked(s.prefs.palette == palette)
                .on_select(move |s: &mut App| actions::set_palette(s, palette)),
        );
    }
    let theme = theme.build(k, layer);
    // A stepper, not a slider: a press zooms both windows at once, where zooming this one
    // mid-drag would move a slider out from under the pointer.
    let step = crate::prefs::zoom_step(s.prefs.zoom);
    let button = |glyph: &'static rune::Icon, name: &str, by: isize, enabled: bool| {
        IconButton::new(glyph)
            .variant(IconButtonVariant::Neutral)
            .control_size(ControlSize::Small)
            .label(name.to_owned())
            .help(name.to_owned())
            .disabled(!enabled)
            .on_press(move |s: &mut App| actions::zoom_by(s, by))
            .build(k)
    };
    let size = row()
        .gap(8.0)
        .center_y()
        .child(button(&glyphs::MINUS, "Smaller", -1, step > 0).key("zoom-out"))
        .child(
            rune::text(format!("{:.0}%", ZOOMS[step] * 100.0))
                .font(k.ty.ui.mono())
                .color(k.c.text_base)
                .w(44.0)
                .align(rune::Align::Center)
                .key("zoom-value"),
        )
        .child(button(&glyphs::PLUS, "Larger", 1, step + 1 < ZOOMS.len()).key("zoom-in"))
        .key("zoom-row");
    let check = Switch::new(s.prefs.check_at_launch)
        .label("Check for updates at launch")
        .hide_label()
        .standard()
        .on_toggle(|s: &mut App| {
            let on = !s.prefs.check_at_launch;
            actions::set_check_at_launch(s, on)
        })
        .build(k)
        .key("check-at-launch");
    let chores = Switch::new(s.prefs.chores_at_launch)
        .label("Look for chores at launch")
        .hide_label()
        .standard()
        .on_toggle(|s: &mut App| {
            let on = !s.prefs.chores_at_launch;
            actions::set_chores_at_launch(s, on)
        })
        .build(k)
        .key("chores-at-launch");
    col()
        .w_full()
        .gap(24.0)
        .child(super::parts::group(
            k,
            "Appearance",
            SettingsGroup::new()
                .row(SettingsRow::new("Mode").control(appearance))
                .row(SettingsRow::new("Theme").control(theme))
                .row(SettingsRow::new("Size").control(size)),
        ))
        .child(super::parts::group(
            k,
            "Editing",
            SettingsGroup::new().row(
                SettingsRow::new("Editor")
                    .description("For soul.md files and lore entries, such as `zed --wait`.")
                    .control(
                        TextInput::new(&s.editor_field)
                            .label("Editor")
                            .placeholder("$VISUAL")
                            .width(Some(200.0))
                            .on_edit(|s: &mut App| &mut s.editor_field)
                            .on_change(|s: &mut App, _| actions::set_editor(s))
                            .build(k)
                            .key("editor"),
                    ),
            ),
        ))
        .child(keyboard(k))
        .child(
            // Both switches act when the app opens.
            super::parts::group(
                k,
                "At launch",
                SettingsGroup::new()
                    .row(SettingsRow::new("Check for updates at launch").control(check))
                    .row(
                        SettingsRow::new("Look for chores at launch")
                            .description("Makes opening slower on machines with many companions.")
                            .control(chores),
                    ),
            ),
        )
        .key("general")
}

/// The app's shortcuts, as the menu bar binds them (`menu.rs`).
fn keyboard(k: &Kit) -> El {
    let keys = |keys: &[&str]| KbdGroup::new(keys.iter().copied()).build(k);
    let shortcut = |title: &str, control: El| SettingsRow::new(title).control(control);
    super::parts::group(
        k,
        "Keyboard",
        SettingsGroup::new()
            .row(shortcut("Settings", keys(&["⌘", ","])))
            .row(shortcut("Toggle sidebar", keys(&["⌘", "B"])))
            .row(shortcut(
                "Zoom",
                row()
                    .gap(8.0)
                    .child(keys(&["⌘", "+"]))
                    .child(keys(&["⌘", "−"]))
                    .child(keys(&["⌘", "0"])),
            )),
    )
    .key("keyboard")
}

fn machines(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    // One row per machine, as Licenses lists its packages: what a machine is, and
    // what to do when it does not answer, are under its row, one open at a time.
    let mut list = col()
        .w_full()
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_weak)
        .radius(k.radius.xl)
        .key("machine-list");
    for (i, m) in s.machines.iter().enumerate() {
        if i > 0 {
            list = list.child(row().w_full().px(16.0).child(parts::rule(k)));
        }
        list = list.child(machine_row(s, m, k));
    }
    let c = col()
        .w_full()
        .gap(16.0)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(parts::heading(k, "Machines").ml(16.0))
                .child(list),
        )
        .child(row().child(parts::docs(k, "/app/settings/#machines").key("machines-docs")));
    dialogs::add_machine(s, k, layer);
    c.child(
        row().w_full().justify_end().child(
            Button::new("Add Machine…")
                .on_press(|s: &mut App| actions::begin_adding(s))
                .build(k)
                .key("settings-add-machine"),
        ),
    )
    .key("machines")
}

/// A machine's row: its dot, name and state in a word, and More Info, which opens the
/// rest under it: what it runs, or what to do when it does not answer and what it said,
/// and its buttons.
fn machine_row(s: &App, m: &Machine, k: &Kit) -> El {
    let (word, ink) = link_word(m, k);
    let open = s.machine_open.as_deref() == Some(m.name.as_str());
    // In lower case, as the sidebar says it: "Clanka" is the app, "clanka" the CLI.
    let summary = word;
    let name = m.name.clone();
    let more = Button::new(if open { "Less Info" } else { "More Info" })
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(move |s: &mut App| {
            s.machine_open =
                (s.machine_open.as_deref() != Some(name.as_str())).then(|| name.clone());
        })
        .build(k)
        .expanded(open)
        .key(format!("more/{}", m.name));
    let head = row()
        .w_full()
        .px(16.0)
        .py(10.0)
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
        .child(more);
    let mut item = col().w_full().child(head);
    if open {
        item = item.child(machine_details(s, m, k));
    }
    item.key(format!("machine-row/{}", m.name))
}

fn machine_details(s: &App, m: &Machine, k: &Kit) -> El {
    // Under the name, past the dot.
    let mut details = col().w_full().pl(38.0).pr(16.0).pb(16.0).gap(10.0);
    match &m.link {
        Link::Failed(why) | Link::Mismatch(why) => {
            details = details.child(meta(k, super::advice(m).unwrap_or_default()));
            if let Some((_, said)) = why.split_once("\n\n")
                && matches!(m.link, Link::Failed(_))
            {
                details = details
                    .child(meta(k, "Output:"))
                    .child(jfalava_ui_rune::code(k, said));
            }
        }
        _ => details = details.child(meta(k, status_line(m, k))),
    }
    let mut buttons = row().gap(6.0).center_y();
    if s.live && !matches!(m.link, Link::Connected(_) | Link::Connecting) {
        let name = m.name.clone();
        buttons = buttons.child(
            Button::new("Try Again")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut App| actions::connect(s, &name))
                .build(k)
                .key(format!("retry/{}", m.name)),
        );
    }
    if m.remote {
        let name = m.name.clone();
        buttons = buttons.child(
            Button::new("Remove")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut App| actions::remove_machine(s, &name))
                .build(k)
                .key(format!("settings-remove/{}", m.name)),
        );
    }
    details
        .child(buttons)
        .key(format!("machine-details/{}", m.name))
}

fn about(s: &App, k: &Kit) -> El {
    let bundled = crate::update::bundle().is_some();
    let (title, action) = crate::update::menu_entry(s, bundled);
    let update = Button::new(title)
        .variant(ButtonVariant::Outline)
        .disabled(action.is_none())
        .on_press_tx(move |s: &mut App, tx| {
            if let Some(act) = action {
                act(s, tx);
                s.checked_in_settings = true;
            }
        })
        .build(k)
        .key("about-update");
    // What a check from here found, beside the button rather than over the main window.
    let found = s
        .checked
        .as_ref()
        .filter(|_| s.checked_in_settings)
        .map(|c| {
            match c {
                Checked::Latest => meta(
                    k,
                    format!(
                        "clanka is up to date: {} is the latest release.",
                        env!("CARGO_PKG_VERSION")
                    ),
                ),
                Checked::Failed(why) => parts::words(
                    k,
                    format!("Could not check for updates: {why}"),
                    k.ty.caption(),
                    k.c.danger.fg,
                ),
            }
            .key("about-checked")
        });
    let link = |name: &'static str, url: &'static str, key: &str| {
        Button::new(name)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press_tx(move |_: &mut App, tx| {
                let _ = tx.open_url(url);
            })
            .build(k)
            .key(key.to_owned())
    };
    col()
        .w_full()
        .gap(24.0)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(parts::title(k, "Clanka"))
                .child(
                    rune::text(format!("Version {}", env!("CARGO_PKG_VERSION")))
                        .font(k.ty.ui)
                        .color(k.c.text_base),
                )
                .child(
                    meta(k, format!("Built with Rune {}", env!("CLANKA_RUNE"))).key("about-rune"),
                )
                .child(meta(
                    k,
                    "Companions that remember, on this Mac and over SSH. The app reads and \
                     repairs them through `clanka rpc`.",
                )),
        )
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(row().gap(8.0).child(update))
                .children(found),
        )
        .child(
            SettingsGroup::new()
                .row(
                    SettingsRow::new("Documentation")
                        .description("clanka.jfa.dev")
                        .control(link("Open", SITE, "about-site")),
                )
                .row(
                    SettingsRow::new("Source")
                        .description("github.com/jfalava/clanka")
                        .control(link("Open", SOURCE, "about-source")),
                )
                .row(SettingsRow::new("License").description("AGPL-3.0-only"))
                .build(k),
        )
        .key("about")
}

/// One of the app's direct dependencies, from `crates/app/licenses.json`, which
/// `bun run --cwd docs licenses` writes with the docs' Licenses page.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub name: String,
    pub license: String,
    pub license_url: String,
    pub excerpt: String,
}

pub fn packages() -> &'static [Package] {
    static PACKAGES: std::sync::OnceLock<Vec<Package>> = std::sync::OnceLock::new();
    PACKAGES.get_or_init(|| {
        serde_json::from_str(include_str!("../../licenses.json"))
            .expect("crates/app/licenses.json, as bun run --cwd docs licenses writes it")
    })
}

/// The app's license and every package it is built with, as the docs' Licenses page lists
/// them: a name and a license badge that open to an excerpt and a link to the full text.
fn licenses(s: &App, k: &Kit) -> El {
    let mut list = col()
        .w_full()
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_weak)
        .radius(k.radius.xl)
        .key("license-list");
    for (i, p) in packages().iter().enumerate() {
        let open = s.license_open.as_deref() == Some(p.name.as_str());
        if i > 0 {
            list = list.child(row().w_full().px(16.0).child(parts::rule(k)));
        }
        let name = p.name.clone();
        let url = p.license_url.clone();
        let item = rune_kit::headless::Disclosure::new(format!("license/{}", p.name), open)
            .label(format!("{}, {}", p.name, p.license))
            .trigger(
                row()
                    .w_full()
                    .px(16.0)
                    .py(12.0)
                    .gap(8.0)
                    .center_y()
                    .hover_brightness(1.08)
                    .child(
                        rune::text(p.name.clone())
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base)
                            .a11y_hidden(),
                    )
                    .child(Badge::new(p.license.clone()).build(k).a11y_hidden())
                    .child(rune::el().grow(1.0))
                    .child(
                        rune::icon(
                            if open {
                                &glyphs::CHEVRON_UP
                            } else {
                                &glyphs::CHEVRON_DOWN
                            },
                            14.0,
                        )
                        .color(k.c.text_muted),
                    ),
            )
            .content_with(|| {
                col()
                    .w_full()
                    .px(16.0)
                    .pb(16.0)
                    .gap(12.0)
                    .child(parts::words(
                        k,
                        if p.excerpt.is_empty() {
                            "See the full license for this project's terms.".to_owned()
                        } else {
                            p.excerpt.replace('\n', " ")
                        },
                        k.ty.caption().italic(),
                        k.c.text_muted,
                    ))
                    .child(
                        row().child(
                            Button::new("View full license ↗")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Small)
                                .on_press_tx(move |_: &mut App, tx| {
                                    let _ = tx.open_url(&url);
                                })
                                .build(k)
                                .key(format!("license-link/{}", p.name)),
                        ),
                    )
            })
            .on_toggle(move |s: &mut App| {
                s.license_open =
                    (s.license_open.as_deref() != Some(name.as_str())).then(|| name.clone());
            })
            .build();
        list = list.child(item);
    }
    col()
        .w_full()
        .gap(16.0)
        .child(meta(
            k,
            "Clanka is released under the GNU Affero General Public License, version 3 only. It \
             is built with the help of these open-source projects, and I am grateful to \
             everyone who works on them.",
        ))
        .child(list)
        .child(meta(
            k,
            "Its type is IBM Plex Sans, Google Sans Code and Zilla Slab, under the SIL Open \
             Font License 1.1, which jfalava-ui-rune bundles. The clanka it runs lists its own \
             packages in the official docs.",
        ))
        .child(row().child(parts::docs(k, "/licenses/").key("licenses-site")))
        .key("licenses")
}
