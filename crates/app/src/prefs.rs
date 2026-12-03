//! What Settings keeps: the theme and whether to look for an update at launch, as JSON in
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
    pub check_at_launch: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            check_at_launch: true,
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
