//! What Settings keeps: the theme, the zoom, whether to look for an update at launch, the
//! editor and the machines folded in the sidebar, as JSON in
//! `settings.json` beside `machines.json`. A file that is not there or does not read keeps
//! the defaults.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// As macOS is.
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "System",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }

    /// Whether the window draws dark, given whether macOS is.
    pub fn dark(self, system_dark: bool) -> bool {
        match self {
            Theme::System => system_dark,
            Theme::Light => false,
            Theme::Dark => true,
        }
    }

    pub fn scheme(self) -> rune::ColorScheme {
        match self {
            Theme::System => rune::ColorScheme::System,
            Theme::Light => rune::ColorScheme::Light,
            Theme::Dark => rune::ColorScheme::Dark,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub theme: Theme,
    /// How large the windows draw everything, 1 as designed: one of [`ZOOMS`].
    pub zoom: f32,
    pub check_at_launch: bool,
    /// Whether Home asks each connected machine for a tidy report, which opens every
    /// companion there.
    pub chores_at_launch: bool,
    /// The command a soul.md or lore entry opens in, as a shell runs it with the file after
    /// it; unset, the login shell's VISUAL, then EDITOR in Terminal.
    pub editor: Option<String>,
    /// The machines whose companions are folded away in the sidebar, by name.
    pub collapsed: std::collections::BTreeSet<String>,
}

/// The zooms Settings' Size slider and View's Zoom In and Zoom Out step through.
pub const ZOOMS: [f32; 6] = [0.9, 1.0, 1.1, 1.25, 1.4, 1.5];

/// The step of [`ZOOMS`] nearest `zoom`, so a value edited by hand still has a place.
pub fn zoom_step(zoom: f32) -> usize {
    (0..ZOOMS.len())
        .min_by(|&a, &b| (ZOOMS[a] - zoom).abs().total_cmp(&(ZOOMS[b] - zoom).abs()))
        .expect("ZOOMS is not empty")
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            zoom: 1.0,
            check_at_launch: true,
            chores_at_launch: false,
            editor: None,
            collapsed: Default::default(),
        }
    }
}

/// Where Settings are kept.
pub fn file() -> Option<PathBuf> {
    crate::machines::machines_file().map(|f| f.with_file_name("settings.json"))
}

pub fn load(path: &Path) -> Prefs {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(path: &Path, prefs: &Prefs) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(prefs).expect("settings serialize");
        std::fs::write(path, text + "\n")
    };
    write().map_err(|e| format!("Could not save {}: {e}", path.display()))
}
