//! Where Hermes keeps itself and its plugins on this machine, for `clanka
//! upgrade`, which replaces the plugin there.

use anyhow::{Context, Result};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The plugin's files. The last is what tells an installed plugin of ours from
/// another by its name, or one from before 0.16, which ran clanka in Python.
pub const PLUGIN: [&str; 3] = ["plugin.yaml", "__init__.py", "memory.py"];

/// Whether clanka's plugin is in `dir`.
pub fn has_plugin(dir: &Path) -> bool {
    dir.join(PLUGIN[2]).is_file()
}

/// Hermes's root directory: `HERMES_HOME`, or its default, [`default_home`].
/// `hermes -p <profile>` exports `HERMES_HOME` as that profile's directory for
/// everything it runs, an agent's terminal included, so a `profiles/<name>`
/// suffix is stripped: the shared plugins and the profiles live in the root
/// above it.
pub fn home() -> Result<PathBuf> {
    match std::env::var_os("HERMES_HOME") {
        Some(home) => Ok(root(PathBuf::from(home))),
        None => Ok(default_home(
            directories::BaseDirs::new()
                .context("no home directory to find Hermes in")?
                .home_dir(),
            std::env::var_os("LOCALAPPDATA"),
        )),
    }
}

/// Where Hermes keeps itself without `HERMES_HOME`, by its own rule
/// (`hermes_constants.py`): `~/.hermes`, and on Windows `hermes` in
/// `local_app_data` (the `LOCALAPPDATA` variable) when that is not empty,
/// else in `AppData\Local` under the home directory.
fn default_home(home_dir: &Path, local_app_data: Option<std::ffi::OsString>) -> PathBuf {
    if cfg!(windows) {
        local_app_data
            .filter(|dir| !dir.is_empty())
            .map_or_else(|| home_dir.join("AppData").join("Local"), PathBuf::from)
            .join("hermes")
    } else {
        home_dir.join(".hermes")
    }
}

fn root(home: PathBuf) -> PathBuf {
    let mut dir = home.as_path();
    while let Some(parent) = dir.parent() {
        if parent.file_name() == Some(OsStr::new("profiles"))
            && let Some(root) = parent.parent()
        {
            return root.to_owned();
        }
        dir = parent;
    }
    home
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hermes_is_where_its_own_rule_puts_it() {
        let home_dir = Path::new("people").join("ana");
        let local = Path::new("elsewhere").join("Local");
        let at = |local_app_data: Option<&Path>| {
            default_home(
                &home_dir,
                local_app_data.map(|dir| dir.as_os_str().to_owned()),
            )
        };
        if cfg!(windows) {
            assert_eq!(at(Some(&local)), local.join("hermes"));
            let fallback = home_dir.join("AppData").join("Local").join("hermes");
            assert_eq!(at(None), fallback);
            assert_eq!(at(Some(Path::new(""))), fallback);
        } else {
            // LOCALAPPDATA means nothing off Windows.
            assert_eq!(at(Some(&local)), home_dir.join(".hermes"));
            assert_eq!(at(None), home_dir.join(".hermes"));
        }
    }

    #[test]
    fn a_profile_directory_resolves_to_the_root_above_it() {
        assert_eq!(
            root(PathBuf::from("/h/.hermes/profiles/nova")),
            PathBuf::from("/h/.hermes")
        );
        assert_eq!(
            root(PathBuf::from("/h/.hermes")),
            PathBuf::from("/h/.hermes")
        );
        assert_eq!(
            root(PathBuf::from("/srv/profiles")),
            PathBuf::from("/srv/profiles")
        );
    }

    #[test]
    fn the_plugin_and_the_blood_cli_are_versioned_with_the_workspace() {
        let manifest = include_str!("../../../hermes/clanka/plugin.yaml");
        let version = format!("version: \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(
            manifest.lines().any(|line| line == version),
            "hermes/clanka/plugin.yaml should say {version}, as Cargo.toml does"
        );
        let blood = include_str!("../../../cli/main.blood");
        let version = format!("pub const VERSION: str = \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(
            blood.lines().any(|line| line == version),
            "cli/main.blood should say {version}, as Cargo.toml does"
        );
        let protocol = format!("pub const PROTOCOL: u32 = {}", clanka_protocol::PROTOCOL);
        let wire = include_str!("../../../cli/wire.blood");
        assert!(
            wire.lines().any(|line| line == protocol),
            "cli/wire.blood should say {protocol}, as crates/protocol does"
        );
    }
}
