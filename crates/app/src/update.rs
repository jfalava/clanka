//! The app's own updates. At launch an app running from its bundle asks
//! GitHub for the latest release; when it is newer, a badge offers it.
//! Update runs the bundle's own `clanka upgrade`, which replaces the bundle
//! and the CLI in ~/.local/bin (see `crates/cli/src/upgrade.rs`), and
//! Relaunch opens the new bundle and quits this one. A development build is
//! not in a bundle and never asks.

use crate::state::App;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread::JoinHandle;

const LATEST: &str = "https://api.github.com/repos/jfalava/clanka/releases/latest";

/// How many of the last lines `clanka upgrade` wrote explain a failure.
const LINES: usize = 12;

/// Where an update stands, as the badge says it.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// This release is newer than the app.
    Available(String),
    Updating(String),
    Done(String),
    Failed {
        latest: String,
        why: String,
    },
}

/// The work behind the badge, on a thread of its own.
pub enum Task {
    /// The latest release, when it is newer than the app.
    Check(JoinHandle<Option<String>>),
    Run(String, JoinHandle<Result<(), String>>),
}

/// The bundle the app runs from, when it runs from one.
pub fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let contents = exe.parent()?.parent()?;
    let bundle = contents.parent()?;
    (contents.file_name()? == "Contents" && bundle.extension()? == "app").then(|| bundle.to_owned())
}

/// Whether `latest` is a later version than `current`, both `x.y.z`.
pub fn newer(latest: &str, current: &str) -> bool {
    let parse = |v: &str| -> Option<Vec<u64>> { v.split('.').map(|p| p.parse().ok()).collect() };
    matches!((parse(latest), parse(current)), (Some(l), Some(c)) if l > c)
}

/// Asks GitHub for the latest release, with the system's curl. Any failure
/// (offline, rate limited) is no update: the badge stays away.
fn latest_newer() -> Option<String> {
    let output = Command::new("/usr/bin/curl")
        .args(["-fsSL", "--max-time", "20", "-H"])
        .arg("Accept: application/vnd.github+json")
        .arg(LATEST)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let release: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let tag = release["tag_name"].as_str()?;
    let latest = tag.strip_prefix('v').unwrap_or(tag);
    newer(latest, env!("CARGO_PKG_VERSION")).then(|| latest.to_owned())
}

/// Runs the bundle's `clanka upgrade`. Its last lines say why it failed.
fn upgrade(bundle: &Path) -> Result<(), String> {
    let output = Command::new(bundle.join("Contents/MacOS/clanka"))
        .arg("upgrade")
        .env("CLANKA_PROGRAM_STATUS", "0")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not run clanka upgrade: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = [output.stdout, output.stderr]
        .iter()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
    Err(lines[lines.len().saturating_sub(LINES)..].join("\n"))
}

/// Whether `clanka upgrade` will replace the Hermes plugin and restart the
/// gateway: the test `install()` in `crates/cli/src/upgrade.rs` makes, the
/// plugin's `_clanka.abi3.so` (`hermes::EXTENSION`) being a file under
/// Hermes's root. That root is `hermes::home()` in `crates/cli/src/hermes.rs`:
/// `$HERMES_HOME` with a `profiles/<name>` suffix stripped, or `~/.hermes`.
/// The app has no dependency on the CLI, so this repeats it; keep the two in
/// step.
pub fn hermes_plugin() -> bool {
    let home = match std::env::var_os("HERMES_HOME") {
        Some(home) => hermes_root(PathBuf::from(home)),
        None => match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(".hermes"),
            None => return false,
        },
    };
    has_plugin(&home)
}

/// Whether Hermes at `home` has clanka's plugin installed.
pub fn has_plugin(home: &Path) -> bool {
    home.join("plugins/clanka/_clanka.abi3.so").is_file()
}

/// `root()` in `crates/cli/src/hermes.rs`: a profile's directory's root.
pub fn hermes_root(home: PathBuf) -> PathBuf {
    let mut dir = home.as_path();
    while let Some(parent) = dir.parent() {
        if parent.file_name() == Some(std::ffi::OsStr::new("profiles"))
            && let Some(root) = parent.parent()
        {
            return root.to_owned();
        }
        dir = parent;
    }
    home
}

fn spawn<T: Send + 'static>(app: &App, work: impl FnOnce() -> T + Send + 'static) -> JoinHandle<T> {
    let wake = app.waker.clone().unwrap_or_else(|| Arc::new(|| {}));
    std::thread::spawn(move || {
        let out = work();
        wake();
        out
    })
}

/// At launch, from a bundle only: removes the bundle an update left beside
/// this one (`.Clanka.app.old`, kept while the old app still ran from it),
/// then asks for the latest release, and looks for the Hermes plugin once.
pub fn check(app: &mut App) {
    let Some(bundle) = bundle() else { return };
    app.hermes = hermes_plugin();
    if let Some(name) = bundle.file_name() {
        let old = bundle.with_file_name(format!(".{}.old", name.to_string_lossy()));
        if old.is_dir() {
            let _ = std::fs::remove_dir_all(old);
        }
    }
    app.update_task = Some(Task::Check(spawn(app, latest_newer)));
}

/// The badge's Update and Try again: runs `clanka upgrade` from the bundle.
pub fn start(app: &mut App) {
    let (Some(Update::Available(latest) | Update::Failed { latest, .. }), Some(bundle)) =
        (app.update.clone(), bundle())
    else {
        return;
    };
    app.update = Some(Update::Updating(latest.clone()));
    app.update_details = false;
    app.update_task = Some(Task::Run(latest, spawn(app, move || upgrade(&bundle))));
}

/// The badge's Relaunch: opens the new bundle as a new process and quits this one.
pub fn relaunch(app: &mut App, tx: &mut rune::Tx) {
    let (Some(Update::Done(latest)), Some(bundle)) = (app.update.clone(), bundle()) else {
        return;
    };
    match Command::new("/usr/bin/open")
        .arg("-n")
        .arg(&bundle)
        .status()
    {
        Ok(status) if status.success() => tx.quit(),
        _ => {
            app.update = Some(Update::Failed {
                latest,
                why: format!(
                    "Updated, but {} did not open; quit this app and open it yourself.",
                    bundle.display()
                ),
            });
        }
    }
}

/// Takes in a finished check or upgrade. True when the badge changed.
pub fn poll(app: &mut App) -> bool {
    let finished = match &app.update_task {
        Some(Task::Check(h)) => h.is_finished(),
        Some(Task::Run(_, h)) => h.is_finished(),
        None => false,
    };
    if !finished {
        return false;
    }
    app.update = match app.update_task.take().expect("finished") {
        Task::Check(h) => h.join().ok().flatten().map(Update::Available),
        Task::Run(latest, h) => Some(match h.join() {
            Ok(Ok(())) => Update::Done(latest),
            Ok(Err(why)) => Update::Failed { latest, why },
            Err(_) => Update::Failed {
                latest,
                why: "The upgrade stopped unexpectedly.".into(),
            },
        }),
    };
    true
}
