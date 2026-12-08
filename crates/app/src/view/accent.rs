//! The accent's drift: the brand's indigo turns slowly toward a bluer shade
//! and back, about once a minute, a step every few seconds rather than every
//! frame, so an idle window redraws only then. Reduced motion keeps the
//! indigo, and the Plain theme puts the text's colour in its place.
//! The owner's choice, 2026-12-08.

use std::sync::OnceLock;
use std::time::Duration;

use rune::Cx;
use rune_kit::Kit;

use crate::state::App;

/// How long each step of the drift is shown.
pub const STEP: Duration = Duration::from_millis(2500);

/// The steps after the brand's own primary, light and dark: OKLCH at the
/// primary's lightness, its hue turned from 277 to 258 and its chroma eased
/// to what sRGB holds there, so no step jumps where the gamut ends.
const LIGHT: [&str; 11] = [
    "#4a3ff3", "#4543f0", "#3f48ed", "#394cea", "#334fe6", "#2d53e3", "#2756df", "#2059db",
    "#185bd7", "#0e5ed3", "#0260cf",
];
const DARK: [&str; 11] = [
    "#7a89ff", "#768aff", "#728bff", "#6e8dfe", "#6a8efe", "#668fff", "#6190fe", "#5c91ff",
    "#5792fe", "#5293ff", "#4b94ff",
];
const STEPS: usize = LIGHT.len() + 1;

/// The step shown at `clock` seconds: out to the bluest and back again.
pub fn step_at(clock: f64) -> usize {
    let n = (clock.max(0.0) / STEP.as_secs_f64()) as usize % (2 * (STEPS - 1));
    if n < STEPS { n } else { 2 * (STEPS - 1) - n }
}

/// The seconds from `clock` to the next step.
pub fn until_next(clock: f64) -> Duration {
    let step = STEP.as_secs_f64();
    Duration::from_secs_f64(step - clock.max(0.0) % step)
}

/// The kit for this window, in the accent's current step, or in black and white.
pub fn kit(s: &App, cx: &Cx<App>) -> &'static Kit {
    let dark = s.dark(cx.system_dark());
    let srgb = rune::theme::blends_srgb();
    if s.prefs.palette == crate::prefs::Palette::Plain {
        static PLAIN: [[OnceLock<Kit>; 2]; 2] = [const { [const { OnceLock::new() }; 2] }; 2];
        return PLAIN[dark as usize][srgb as usize].get_or_init(|| {
            let ink = jfalava_ui_rune::color(dark, "foreground");
            rune::theme::with_blend(srgb, || jfalava_ui_rune::kit_with_primary(dark, ink))
        });
    }
    let step = if cx.is_reduced_motion() { 0 } else { s.accent };
    if step == 0 {
        return jfalava_ui_rune::kit(dark);
    }
    // Each built once per appearance and blend mode, as jfalava_ui_rune::kit is.
    static KITS: [[[OnceLock<Kit>; STEPS]; 2]; 2] =
        [const { [const { [const { OnceLock::new() }; STEPS] }; 2] }; 2];
    KITS[dark as usize][srgb as usize][step].get_or_init(|| {
        let hex = (if dark { DARK } else { LIGHT })[step - 1];
        let primary = rune::color::hex(hex).expect("the drift's colours are hex");
        rune::theme::with_blend(srgb, || jfalava_ui_rune::kit_with_primary(dark, primary))
    })
}
