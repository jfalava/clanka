//! The clanka app: the companions on this Mac and on other machines, read
//! and repaired through `clanka rpc` (`docs/src/content/docs/cli/rpc.mdx`).
//! It opens no database itself.
//!
//! `cargo run -p clanka-app` opens the window. Debug builds also render
//! headless: `-- --snap out.png --scene memories --size 1100x720 [--theme dark]`;
//! `--list-scenes` names the scenes in `fixtures.rs`; add `--window settings` for the
//! Settings window.

mod actions;
mod editor;
mod fixtures;
mod machines;
mod menu;
mod prefs;
mod rpc;
mod state;
mod text;
mod update;
mod view;

#[cfg(test)]
mod tests;

use rune::{AppSpec, Chrome, Tx};
use state::App;

pub fn spec() -> AppSpec<App> {
    AppSpec {
        scenes: fixtures::SCENES,
        min_size: Some((820.0, 560.0)),
        setup: Some(|s: &mut App, waker| s.waker = Some(waker)),
        poll: Some(|s: &mut App, clock, tx: &mut Tx| {
            let mut changed = actions::poll(s);
            let step = view::accent::step_at(clock);
            changed |= std::mem::replace(&mut s.accent, step) != step;
            tx.wake_after(view::accent::until_next(clock));
            // The Plain theme's fonts: SF Pro behind the sans slot of every window, and New
            // York, registered once read (again is free), for `parts::serif`.
            let sans = view::parts::sans(s);
            if std::mem::replace(&mut s.sans, sans) != sans {
                if s.prefs.palette == prefs::Palette::Plain
                    && let Ok(bytes) = std::fs::read(view::parts::NEW_YORK.1)
                {
                    tx.add_font(bytes);
                }
                tx.set_font_families(sans, jfalava_ui_rune::FAMILIES.1);
                changed = true;
            }
            // An edit in the user's editor is looked for twice a second.
            if s.editing.as_ref().is_some_and(editor::Edit::watching) {
                tx.wake_after(std::time::Duration::from_millis(500));
            }
            changed
        }),
        fonts: jfalava_ui_rune::FONTS,
        families: jfalava_ui_rune::FAMILIES,
        ..AppSpec::new("clanka", (1100.0, 720.0), App::new, view::view)
    }
}

/// The app as it runs, for `main` and the tests.
pub fn app() -> rune::App<App> {
    rune::App::new(spec())
        .chrome(Chrome {
            full_size_content: true,
            traffic_lights: Some((16.0, 25.0)),
            drag_regions: true,
        })
        .on_key_capture(menu::zoom_keys)
}

/// AppKit shows a tooltip after the pointer rests 1.5 to 2 seconds, too long
/// for a machine's status on its name; a quarter second here, unless
/// `defaults write dev.jfa.clanka NSInitialToolTipDelay -int <ms>` says otherwise.
#[cfg(target_os = "macos")]
fn tooltip_delay() {
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSDictionary, NSNumber, NSString, NSUserDefaults};
    let key = NSString::from_str("NSInitialToolTipDelay");
    let ms = NSNumber::new_isize(250);
    let ms: &AnyObject = &ms;
    let fallback = NSDictionary::<NSString, AnyObject>::from_slices(&[&*key], &[ms]);
    // SAFETY: registerDefaults takes string keys to objects, which this is.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&fallback) };
}

fn main() {
    #[cfg(target_os = "macos")]
    tooltip_delay();
    rune::prewarm_gpu();
    let mut app = app();
    // A headless render reaches Settings with `--window settings --scene settings-general`;
    // a real launch opens it from the menu.
    if cfg!(debug_assertions) && std::env::args().any(|a| a == "--window") {
        app.shared_window(view::settings::window());
    }
    let handle = app.handle();
    // Connections start once the window is up; a headless run skips this, so
    // scenes and tests start no process.
    app.on_ready(move |_| {
        let menu_bar = handle.clone();
        handle.update(move |s, tx| {
            tx.instant();
            s.menu_bar = Some(menu_bar);
            actions::start(s);
            menu::sync(s);
        })
    })
    .run();
}
