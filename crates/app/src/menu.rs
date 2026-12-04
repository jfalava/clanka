//! The app's own items in the menu bar: in the Clanka menu after About, the update item
//! (`update::menu_entry`), Settings… (⌘,) and Find Tics…; in View, Toggle Sidebar (⌘B), Actual Size (⌘0),
//! Zoom In (⌘+) and Zoom Out (⌘−). Rune's
//! `set_menu` replaces them all at once, so [`sync`] sets them together, and only when the
//! update item says something new.

use crate::state::App;
use rune::{Chord, KeyEvent, MenuItem, Shortcut, Tx};

/// ⌘, opens Settings, as it does in every Mac app.
pub const SETTINGS: &str = "super+comma";
/// ⌘B shows and hides the sidebar, as in VS Code; the app has no text to make bold.
pub const SIDEBAR: &str = "super+b";
/// The zoom keys every Mac app with a page zoom takes.
pub const ACTUAL_SIZE: &str = "super+0";
pub const ZOOM_IN: &str = "super+equal";
pub const ZOOM_OUT: &str = "super+minus";

/// ⌘+, ⌘=, ⌘− and ⌘0 by the character the key types in the current layout, ahead of the menu.
/// The menu matches its items by the US key ("="), which on a Spanish layout is ⇧0, so ⌘+
/// did nothing there; "plus" is the + key with or without the Shift that types it.
pub fn zoom_keys(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let any = |chords: &[&str]| {
        chords.iter().any(|c| {
            c.parse::<Chord>()
                .expect("a chord Rune knows")
                .matches_tx(ev, tx)
        })
    };
    if any(&["mod+plus", "mod+="]) {
        crate::actions::zoom_by(s, 1);
    } else if any(&["mod+minus"]) {
        crate::actions::zoom_by(s, -1);
    } else if any(&["mod+0"]) {
        crate::actions::set_zoom(s, 1.0);
    } else {
        return false;
    }
    true
}

fn shortcut(s: &str) -> Shortcut {
    s.parse().expect("a shortcut Rune knows")
}

/// The items, with the update item as `update::menu_entry` says it.
pub fn items(app: &App, bundled: bool) -> Vec<MenuItem<App>> {
    let (title, action) = crate::update::menu_entry(app, bundled);
    vec![
        MenuItem::new(title, action.unwrap_or(|_, _| {}))
            .id("update")
            .enabled(action.is_some()),
        MenuItem::new("Settings…", |s: &mut App, tx: &mut Tx| {
            crate::actions::open_settings(s, tx, None)
        })
        .id("settings")
        .after("update")
        .key_equivalent(shortcut(SETTINGS)),
        MenuItem::new("Find Tics…", |s: &mut App, _| {
            crate::actions::open_tics(s)
        })
        .id("find-tics")
        .after("settings"),
        MenuItem::new("Toggle Sidebar", |s: &mut App, _| s.sidebar.toggle())
            .id("toggle-sidebar")
            .menu("View")
            .key_equivalent(shortcut(SIDEBAR)),
        MenuItem::new("Actual Size", |s: &mut App, _| {
            crate::actions::set_zoom(s, 1.0)
        })
        .id("actual-size")
        .menu("View")
        .after("toggle-sidebar")
        .key_equivalent(shortcut(ACTUAL_SIZE)),
        MenuItem::new("Zoom In", |s: &mut App, _| crate::actions::zoom_by(s, 1))
            .id("zoom-in")
            .menu("View")
            .after("actual-size")
            .key_equivalent(shortcut(ZOOM_IN)),
        MenuItem::new("Zoom Out", |s: &mut App, _| crate::actions::zoom_by(s, -1))
            .id("zoom-out")
            .menu("View")
            .after("zoom-in")
            .key_equivalent(shortcut(ZOOM_OUT)),
    ]
}

/// Puts the items in the menu bar when the update item says something new. Before the window
/// is up, and in headless runs, there is no menu bar.
pub fn sync(app: &mut App) {
    let Some(handle) = &app.menu_bar else { return };
    let bundled = crate::update::bundle().is_some();
    let (title, action) = crate::update::menu_entry(app, bundled);
    let shown = (title, action.is_some());
    if app.menu_shown.as_ref() == Some(&shown) {
        return;
    }
    if handle.set_menu(items(app, bundled)).is_ok() {
        app.menu_shown = Some(shown);
    }
}
