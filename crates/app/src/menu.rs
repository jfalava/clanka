//! The app's own items in the menu bar: in the Clanka menu after About, the update item
//! (`update::menu_entry`) and Settings… (⌘,); in View, Toggle Sidebar (⌃⌘S). Rune's
//! `set_menu` replaces them all at once, so [`sync`] sets them together, and only when the
//! update item says something new.

use crate::state::App;
use rune::{MenuItem, Shortcut, Tx};

/// ⌘, opens Settings, as it does in every Mac app.
pub const SETTINGS: &str = "super+comma";
/// ⌃⌘S shows and hides the sidebar, as in Finder and Mail.
pub const SIDEBAR: &str = "ctrl+super+s";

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
        MenuItem::new("Toggle Sidebar", |s: &mut App, _| s.sidebar.toggle())
            .id("toggle-sidebar")
            .menu("View")
            .key_equivalent(shortcut(SIDEBAR)),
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
