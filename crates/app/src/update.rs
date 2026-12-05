//! The app's own updates. At launch an app running from its bundle asks
//! GitHub for the latest release; when it is newer, a badge offers it.
//! Update runs the bundle's own `clanka upgrade`, which replaces the bundle
//! and the CLI in ~/.local/bin (see `crates/cli/src/upgrade.rs`), and
//! Relaunch opens the new bundle and quits this one. A development build is
//! not in a bundle and never asks.
//!
//! The app menu holds the same steps, after About, as Amp's does: Check for
//! Updates…, then Update to <version>, Update Ready: Relaunch or Try Again.
//! A check asked for there says when there is nothing newer, or why it could
//! not ask; the one at launch stays quiet.

use crate::state::App;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;

const LATEST: &str = "https://api.github.com/repos/jfalava/clanka/releases/latest";

/// How many of the last lines `clanka upgrade` wrote explain a failure.
const LINES: usize = 12;

/// Where an update stands, as the badge says it.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// This release is newer than the app.
    Available(String),
    Updating {
        latest: String,
        step: Step,
    },
    /// Installed. `note` is what `clanka upgrade` said when a step after
    /// the install failed, such as Hermes' gateway refusing a restart without
    /// a terminal while a session was live.
    Done {
        latest: String,
        note: Option<String>,
    },
    Failed {
        latest: String,
        why: String,
    },
}

/// What `clanka upgrade` is doing. Where the Hermes plugin is, the profiles'
/// refresh after the install takes minutes, so the badge names each step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Downloading the release and putting it in place.
    Installing,
    /// Installed; bringing the Hermes profiles up to the new plugin.
    Refreshing,
    /// Restarting Hermes' gateway, which runs the plugin it loaded until then.
    Restarting,
}

impl Step {
    /// The step a line `clanka upgrade` printed begins, from the lines
    /// `crates/cli/src/upgrade.rs` and `restart_gateway` in
    /// `crates/cli/src/hermes.rs` print to a pipe: `clanka 0.8.3 is now
    /// 0.9.0: <path>` once installed, then `Restarting …`.
    pub fn after(line: &str) -> Option<Step> {
        if line.starts_with("Restarting ") {
            Some(Step::Restarting)
        } else if line.starts_with("clanka ") && line.contains(" is now ") {
            Some(Step::Refreshing)
        } else {
            None
        }
    }
}

/// What a check asked for from the menu found, when there is no update to offer.
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    Latest,
    Failed(String),
}

/// The work behind the badge, on a thread of its own.
pub enum Task {
    /// The latest release, when it is newer than the app; true when the
    /// menu asked, so the answer is shown even when there is nothing newer.
    Check(bool, JoinHandle<Result<Option<String>, String>>),
    /// The release, the upgrade, and the steps it began.
    Run(
        String,
        JoinHandle<Result<Option<String>, String>>,
        Receiver<Step>,
    ),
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

/// Asks GitHub for the latest release, with the system's curl: the release
/// when it is newer than the app, or why it could not ask (offline, rate
/// limited), which only a check from the menu shows.
fn latest_newer() -> Result<Option<String>, String> {
    let output = Command::new("/usr/bin/curl")
        .args(["-fsSL", "--max-time", "20", "-H"])
        .arg("Accept: application/vnd.github+json")
        .arg(LATEST)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not run curl: {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(match said.trim() {
            "" => "GitHub did not answer.".to_owned(),
            said => said.to_owned(),
        });
    }
    let tag = serde_json::from_slice::<serde_json::Value>(&output.stdout)
        .ok()
        .and_then(|release| release["tag_name"].as_str().map(str::to_owned))
        .ok_or("GitHub's answer named no release.")?;
    let latest = tag.strip_prefix('v').unwrap_or(&tag);
    Ok(newer(latest, env!("CARGO_PKG_VERSION")).then(|| latest.to_owned()))
}

/// Runs the bundle's `clanka upgrade`. Its last lines say why it failed.
/// It puts the new bundle in place before it refreshes the Hermes profiles
/// and restarts the gateway, so when one of those fails the update is
/// installed all the same: then the answer is Ok, with what it said.
/// `step` hears each step as its line arrives.
pub(crate) fn upgrade(
    bundle: &Path,
    latest: &str,
    step: impl Fn(Step),
) -> Result<Option<String>, String> {
    let clanka = bundle.join("Contents/MacOS/clanka");
    let mut child = Command::new(&clanka)
        .arg("upgrade")
        .env("CLANKA_PROGRAM_STATUS", "0")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not run clanka upgrade: {e}"))?;
    let stderr = child.stderr.take().expect("piped");
    let errors = std::thread::spawn(move || std::io::read_to_string(stderr).unwrap_or_default());
    let mut said = String::new();
    let stdout = BufReader::new(child.stdout.take().expect("piped"));
    for line in stdout.lines().map_while(Result::ok) {
        if let Some(next) = Step::after(&line) {
            step(next);
        }
        said.push_str(&line);
        said.push('\n');
    }
    let status = child
        .wait()
        .map_err(|e| format!("Could not wait for clanka upgrade: {e}"))?;
    said.push_str(&errors.join().unwrap_or_default());
    if status.success() {
        return Ok(None);
    }
    let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
    let why = lines[lines.len().saturating_sub(LINES)..].join("\n");
    let installed = Command::new(&clanka)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|v| String::from_utf8_lossy(&v.stdout).trim() == format!("clanka {latest}"));
    if installed { Ok(Some(why)) } else { Err(why) }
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

pub(crate) fn spawn<T: Send + 'static>(
    app: &App,
    work: impl FnOnce() -> T + Send + 'static,
) -> JoinHandle<T> {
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
    // Settings' Check for updates at launch, off: only the menu asks.
    if !app.prefs.check_at_launch {
        return;
    }
    app.update_task = Some(Task::Check(false, spawn(app, latest_newer)));
}

/// The menu's Check for Updates…: asks now, and says what it found.
pub fn check_now(app: &mut App) {
    if app.update.is_some() || app.update_task.is_some() || bundle().is_none() {
        return;
    }
    app.update_task = Some(Task::Check(true, spawn(app, latest_newer)));
}

/// The app menu's update item: what it says, and what picking it does, or
/// None while it is greyed out. `bundled` is whether the app runs from its
/// bundle; a development build can check for nothing.
#[allow(clippy::type_complexity)]
pub fn menu_entry(app: &App, bundled: bool) -> (String, Option<fn(&mut App, &mut rune::Tx)>) {
    match &app.update {
        Some(Update::Available(latest)) => {
            (format!("Update to clanka {latest}"), Some(|s, _| start(s)))
        }
        Some(Update::Updating { latest, .. }) => (format!("Updating to clanka {latest}…"), None),
        Some(Update::Done { .. }) => ("Update Ready: Relaunch".into(), Some(relaunch)),
        Some(Update::Failed { .. }) => ("Update Failed: Try Again".into(), Some(|s, _| start(s))),
        None if matches!(app.update_task, Some(Task::Check(..))) => {
            ("Checking for Updates…".into(), None)
        }
        None => (
            "Check for Updates…".into(),
            bundled.then_some(|s: &mut App, _: &mut rune::Tx| {
                s.checked_in_settings = false;
                check_now(s)
            }),
        ),
    }
}

/// The badge's Update and Try again: runs `clanka upgrade` from the bundle.
pub fn start(app: &mut App) {
    let (Some(Update::Available(latest) | Update::Failed { latest, .. }), Some(bundle)) =
        (app.update.clone(), bundle())
    else {
        return;
    };
    app.update = Some(Update::Updating {
        latest: latest.clone(),
        step: Step::Installing,
    });
    app.update_details = false;
    let version = latest.clone();
    let (steps, heard) = channel();
    let wake = app.waker.clone();
    let run = spawn(app, move || {
        upgrade(&bundle, &version, |step| {
            let _ = steps.send(step);
            if let Some(wake) = &wake {
                wake();
            }
        })
    });
    app.update_task = Some(Task::Run(latest, run, heard));
}

/// The badge's Relaunch: opens the new bundle as a new process and quits this one.
pub fn relaunch(app: &mut App, tx: &mut rune::Tx) {
    let (Some(Update::Done { latest, .. }), Some(bundle)) = (app.update.clone(), bundle()) else {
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
    let mut stepped = false;
    if let Some(Task::Run(latest, _, heard)) = &app.update_task
        && let Some(step) = heard.try_iter().last()
    {
        app.update = Some(Update::Updating {
            latest: latest.clone(),
            step,
        });
        stepped = true;
    }
    let finished = match &app.update_task {
        Some(Task::Check(_, h)) => h.is_finished(),
        Some(Task::Run(_, h, _)) => h.is_finished(),
        None => false,
    };
    if !finished {
        return stepped;
    }
    app.update = match app.update_task.take().expect("finished") {
        Task::Check(asked, h) => {
            let found = h
                .join()
                .unwrap_or_else(|_| Err("The check stopped unexpectedly.".into()));
            if asked {
                // Settings closed while it asked: the main window answers.
                app.checked_in_settings &= app.settings.is_some();
                app.checked = match &found {
                    Ok(Some(_)) => None,
                    Ok(None) => Some(Checked::Latest),
                    Err(why) => Some(Checked::Failed(why.clone())),
                };
            }
            found.ok().flatten().map(Update::Available)
        }
        Task::Run(latest, h, _) => Some(match h.join() {
            Ok(Ok(note)) => Update::Done { latest, note },
            Ok(Err(why)) => Update::Failed { latest, why },
            Err(_) => Update::Failed {
                latest,
                why: "The upgrade stopped unexpectedly.".into(),
            },
        }),
    };
    true
}
