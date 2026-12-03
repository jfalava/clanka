//! The clanka app: the companions on this Mac and on other machines, read
//! and repaired through `clanka rpc` (`docs/src/content/docs/cli/rpc.mdx`).
//! It opens no database itself.
//!
//! `cargo run -p clanka-app` opens the window. Debug builds also render
//! headless: `-- --snap out.png --scene memories --size 1100x720 [--theme dark]`;
//! `--list-scenes` names the scenes in `fixtures.rs`.

mod actions;
mod fixtures;
mod machines;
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
        poll: Some(|s: &mut App, _, _: &mut Tx| actions::poll(s)),
        fonts: jfalava_ui_rune::FONTS,
        families: jfalava_ui_rune::FAMILIES,
        ..AppSpec::new("clanka", (1100.0, 720.0), App::new, view::view)
    }
}

fn main() {
    rune::prewarm_gpu();
    let app = rune::App::new(spec()).chrome(Chrome {
        full_size_content: true,
        traffic_lights: Some((16.0, 25.0)),
        drag_regions: true,
    });
    let handle = app.handle();
    // Connections start once the window is up; a headless run skips this, so
    // scenes and tests start no process.
    app.on_ready(move |_| {
        let menu_bar = handle.clone();
        handle.update(move |s, tx| {
            tx.instant();
            s.menu_bar = Some(menu_bar);
            actions::start(s);
            update::sync_menu(s);
        })
    })
    .run();
}
