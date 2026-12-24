//! The little the engine reads of this machine: which symbols config.toml asks
//! for, a file's checksum, and the efforts a model takes.

use crate::ui::GlyphSetting;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// `[ui] glyphs` of config.toml, or the usual when it doesn't say. A file that
/// is wrong is for the Blood `clanka` to report: nothing here needs the rest.
pub fn glyphs() -> GlyphSetting {
    #[derive(Default, Deserialize)]
    struct Config {
        #[serde(default)]
        ui: Ui,
    }
    #[derive(Default, Deserialize)]
    struct Ui {
        #[serde(default)]
        glyphs: GlyphSetting,
    }
    config_file()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| toml::from_str::<Config>(&text).ok())
        .unwrap_or_default()
        .ui
        .glyphs
}

/// config.toml: under `$CLANKA_HOME` when it is set and not empty, else in the
/// platform's local directory, which keeps clanka out of the roaming profile on
/// Windows.
fn config_file() -> Option<PathBuf> {
    let config = match std::env::var_os("CLANKA_HOME").filter(|home| !home.is_empty()) {
        Some(home) => PathBuf::from(home).join("config"),
        None => directories::ProjectDirs::from("", "", "clanka")?
            .config_local_dir()
            .to_owned(),
    };
    Some(config.join("config.toml"))
}

/// How hard a model thinks before it answers: the levels of the
/// OpenAI-compatible `reasoning_effort`, which are Hermes's too. A model takes
/// the ones it knows; which those are is between it and its endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Effort {
    /// No thinking, on a model that can go without.
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }
}

/// The SHA-256 of a file's contents, as lowercase hex.
pub fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buf)
            .with_context(|| format!("reading {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
