//! The Settings window (Clanka › Settings…, ⌘,): the theme and the launch check in General,
//! the machines and their connections in Machines, the version and the links in About. It is a
//! second window on the app's own state, so what it changes shows in the main one at once.

use super::parts::{self, dot, meta};
use super::{dialogs, link_word};
use crate::actions;
use crate::prefs::Theme;
use crate::state::{App, Link, Machine, SettingsTab};
use jfalava_ui_rune::{SettingsGroup, SettingsRow, Tabs, display};
use rune::{Cx, El, SharedWindowSpec, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Switch};

const SITE: &str = "https://clanka.jfa.dev";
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
        .on_close(|s: &mut App, _| s.settings = None)
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let k = jfalava_ui_rune::kit(s.dark(cx.system_dark()));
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
        SettingsTab::General => general(s, k),
        SettingsTab::Machines => machines(s, k, &mut layer),
        SettingsTab::About => about(s, k),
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
        .child(parts::scroll("settings-page", content));
    rune_kit::root(body, layer)
}

fn general(s: &App, k: &Kit) -> El {
    let labels = Theme::ALL.map(Theme::label);
    let theme = SegmentedControl::new(&labels, Theme::ALL.iter().position(|t| *t == s.prefs.theme))
        .label("Theme")
        .fit()
        .on_pick(|s: &mut App, i, _| actions::set_theme(s, Theme::ALL[i]))
        .build(k)
        .key("theme");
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
    col()
        .w_full()
        .gap(24.0)
        .child(
            SettingsGroup::titled("Appearance")
                .row(
                    SettingsRow::new("Theme")
                        .description("Follow macOS, or keep Clanka light or dark.")
                        .control(theme),
                )
                .build(k),
        )
        .child(
            SettingsGroup::titled("Updates")
                .row(
                    SettingsRow::new("Check for updates at launch")
                        .description(
                            "Asks GitHub for a newer release when Clanka opens. Check for \
                             Updates… in the Clanka menu asks whenever you pick it.",
                        )
                        .control(check),
                )
                .build(k),
        )
        .key("general")
}

fn machines(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let rows = s.machines.iter().map(|m| machine_row(s, m, k));
    let c = col().w_full().gap(16.0).child(
        SettingsGroup::titled("Machines")
            .rows(rows)
            .build(k)
            .key("machine-list"),
    );
    dialogs::add_machine(s, k, layer, true);
    c.child(
        row().w_full().justify_end().child(
            Button::new("Add Machine…")
                .on_press(|s: &mut App| actions::begin_adding(s, true))
                .build(k)
                .key("settings-add-machine"),
        ),
    )
    .key("machines")
}

fn machine_row(s: &App, m: &Machine, k: &Kit) -> SettingsRow {
    let (word, ink) = link_word(m, k);
    let description = match &m.link {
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
        // What to do about it, without what the process said: that is on the machine's page.
        Link::Failed(why) | Link::Mismatch(why) => why
            .split_once("\n\n")
            .map_or(why.lines().next().unwrap_or_default(), |(advice, _)| advice)
            .replace('`', ""),
        _ => {
            let mut w = word;
            if let Some(first) = w.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            w
        }
    };
    let mut controls = row().gap(6.0).center_y();
    if s.live && !matches!(m.link, Link::Connected(_) | Link::Connecting) {
        let name = m.name.clone();
        controls = controls.child(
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
        controls = controls.child(
            Button::new("Remove")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut App| actions::remove_machine(s, &name))
                .build(k)
                .key(format!("settings-remove/{}", m.name)),
        );
    }
    SettingsRow::new(m.name.clone())
        .description(description)
        .leading(dot(ink))
        .control(controls)
        .key(format!("machine-row/{}", m.name))
}

fn about(s: &App, k: &Kit) -> El {
    let bundled = crate::update::bundle().is_some();
    let (title, action) = crate::update::menu_entry(s, bundled);
    let update = Button::new(title)
        .variant(ButtonVariant::Outline)
        .disabled(action.is_none())
        .on_press_tx(move |s: &mut App, tx| {
            if let Some(act) = action {
                act(s, tx)
            }
        })
        .build(k)
        .key("about-update");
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
                .child(display(k, "Clanka"))
                .child(
                    rune::text(format!("Version {}", env!("CARGO_PKG_VERSION")))
                        .font(k.ty.ui)
                        .color(k.c.text_base),
                )
                .child(meta(
                    k,
                    "Companions that remember, on this Mac and over SSH. The app reads and \
                     repairs them through `clanka rpc`.",
                )),
        )
        .child(row().gap(8.0).child(update))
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
