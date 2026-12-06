//! `clanka hermes`: a companion as a Hermes profile, Nightshade, the agent
//! that interviews you and makes one, and the refresh that brings both up to a
//! new build. All drive the `hermes` CLI, so they work the same from a shell
//! and from an agent's terminal tool.

use anyhow::{Context, Result, bail};
use clanka::setup::Effort;
use clanka::status;
use clanka_core::soul::Soul;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The extension's file name: Python on Windows imports `.pyd` and has no abi3
/// suffix for it.
pub const EXTENSION: &str = if cfg!(windows) {
    "_clanka.pyd"
} else {
    "_clanka.abi3.so"
};
/// Where a companion's profile keeps the path of its soul.md.
const SOUL_SETTING: &str = "plugins.entries.clanka.settings.soul";
const NIGHTSHADE: &str = include_str!("../../../hermes/nightshade/SOUL.md");
const CLI_HINT: &str = "Plain terminal: markdown does not render, so write plain text.";
const TELEGRAM_HINT: &str =
    "You are on Telegram: short messages, *bold* and _italic_ render, nothing fancier.";
/// Hermes's own hint for an app that talks to its API server forbids asterisks
/// and code fences, and Haiku then drops the marks a soul asks for.
const API_HINT: &str =
    "A chat app: write as your persona says, with the marks it asks for and no other formatting.";
/// Every platform Hermes has a toolset key for; a companion offers clanka's
/// tools on all of them.
const PLATFORMS: [&str; 20] = [
    "cli",
    "telegram",
    "discord",
    "slack",
    "whatsapp",
    "whatsapp_cloud",
    "signal",
    "bluebubbles",
    "email",
    "mattermost",
    "matrix",
    "dingtalk",
    "feishu",
    "wecom",
    "wecom_callback",
    "weixin",
    "qqbot",
    "yuanbao",
    "webhook",
    "api_server",
];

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

/// The `hermes` to run: the one on PATH, else `~/.local/bin/hermes`, where
/// Hermes's installer puts it. An app opened from the Finder has a PATH
/// without `~/.local/bin`, and Clanka.app's Update runs `clanka upgrade`
/// with it.
#[cfg(not(windows))]
fn program() -> PathBuf {
    let on_path = std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join("hermes").is_file()));
    let installed = directories::BaseDirs::new()
        .map(|dirs| dirs.home_dir().join(".local/bin/hermes"))
        .filter(|hermes| hermes.is_file());
    match installed {
        Some(hermes) if !on_path => hermes,
        _ => PathBuf::from("hermes"),
    }
}

/// The `hermes.exe` to run, by its full path, so the file looked at is the
/// one run: the first on PATH, else `bin\hermes.exe` in Hermes's root, where
/// its installer puts it, else the bare name for the error to say so.
#[cfg(windows)]
fn program() -> PathBuf {
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("hermes.exe"))
            .find(|hermes| hermes.is_file())
    });
    let installed = || {
        home()
            .ok()
            .map(|home| home.join("bin").join("hermes.exe"))
            .filter(|hermes| hermes.is_file())
    };
    on_path
        .or_else(installed)
        .unwrap_or_else(|| PathBuf::from("hermes"))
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

/// Runs `hermes [-p profile] args…` against `home`, quietly; its output is shown
/// only when it fails.
fn hermes(home: &Path, profile: Option<&str>, args: &[&str]) -> Result<()> {
    status::detail(&step(profile, args));
    let mut command = Command::new(program());
    if let Some(profile) = profile {
        command.args(["-p", profile]);
    }
    let output = command
        .args(args)
        .env("HERMES_HOME", home)
        .stdin(Stdio::null())
        .output()
        .context("running hermes; is it on PATH?")?;
    if !output.status.success() {
        bail!(
            "hermes {} failed:\n{}{}",
            args.join(" "),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

/// A `hermes` call in a few words, for the status line. A `config set` is named
/// by its key alone: the value can be a provider's settings.
fn step(profile: Option<&str>, args: &[&str]) -> String {
    let call = match args {
        ["config", "set", .., key, _] => format!("config set {key}"),
        _ => args.join(" "),
    };
    match profile {
        Some(profile) => format!("{profile}: hermes {call}"),
        None => format!("hermes {call}"),
    }
}

/// `hermes [-p profile] config get key --json --raw`: None when the key is not
/// set.
fn config_get(home: &Path, profile: Option<&str>, key: &str) -> Result<Option<serde_json::Value>> {
    let mut command = Command::new(program());
    if let Some(profile) = profile {
        command.args(["-p", profile]);
    }
    let output = command
        .args(["config", "get", key, "--json", "--raw"])
        .env("HERMES_HOME", home)
        .stdin(Stdio::null())
        .output()
        .context("running hermes; is it on PATH?")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        // Hermes has printed this on stdout and, in later versions, on stderr.
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stdout.contains("Config key not set") || stderr.contains("Config key not set") {
            return Ok(None);
        }
        bail!("hermes config get {key} failed:\n{stdout}{stderr}");
    }
    let json = stdout.lines().last().unwrap_or_default();
    Ok(Some(serde_json::from_str(json).with_context(|| {
        format!("hermes config get {key} did not print JSON: {json}")
    })?))
}

/// Gives the profile the root's own model endpoints: its `providers:` dict,
/// the aliases that name them, the reasoning effort each model wants and what
/// each model can do (`model_overrides`), whether a model is asked to title
/// sessions, and the secrets they read. `hermes -p` loads only the profile's .env and drops
/// keys inherited from the shell, so a provider the root reaches is unreachable
/// from a profile until its key is in the profile's .env too. Nothing is
/// removed from the profile and existing keys are kept.
fn share_providers(home: &Path, profile: &str, dir: &Path) -> Result<()> {
    let Some(providers) = config_get(home, None, "providers")? else {
        return Ok(());
    };
    let Some(providers) = providers.as_object().filter(|p| !p.is_empty()) else {
        return Ok(());
    };
    for (key, value, depth) in [
        (
            "providers",
            Some(serde_json::Value::Object(providers.clone())),
            1,
        ),
        ("model.aliases", config_get(home, None, "model.aliases")?, 1),
        (EFFORT_BY_MODEL, config_get(home, None, EFFORT_BY_MODEL)?, 1),
        // Provider, then model, then setting. Every custom endpoint is the
        // one provider `custom` here, so a profile's own models under it
        // must survive the root's.
        (
            "model_overrides",
            config_get(home, None, "model_overrides")?,
            3,
        ),
    ] {
        let Some(root) = value.as_ref().and_then(|v| v.as_object()) else {
            continue;
        };
        // The root's entries win over the profile's, and the profile keeps any of
        // its own. Hermes replaces a non-empty section only with --force.
        let mut merged = config_get(home, Some(profile), key)?
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let before = merged.clone();
        merge(&mut merged, root, depth);
        if merged != before {
            let merged = serde_json::Value::Object(merged).to_string();
            hermes(
                home,
                Some(profile),
                &["config", "set", "--force", key, &merged],
            )?;
        }
    }
    // Some endpoints refuse the request that asks a model to title a session.
    // `config get` fills in Hermes's defaults, so "on" may not be the root's
    // choice while "off" always is: only "off" is passed on.
    let off = Some(serde_json::Value::Bool(false));
    if config_get(home, None, TITLE_BY_MODEL)? == off
        && config_get(home, Some(profile), TITLE_BY_MODEL)? != off
    {
        hermes(
            home,
            Some(profile),
            &["config", "set", TITLE_BY_MODEL, "false"],
        )?;
    }
    let key_envs: Vec<&str> = providers
        .values()
        .filter_map(|p| p.get("key_env")?.as_str())
        .collect();
    if key_envs.is_empty() {
        return Ok(());
    }
    let root_env = std::fs::read_to_string(home.join(".env")).unwrap_or_default();
    let env_path = dir.join(".env");
    let mut env = std::fs::read_to_string(&env_path).unwrap_or_default();
    let (lines, missing) = missing_env_lines(&root_env, &env, &key_envs);
    for name in missing {
        clanka::ui::warning(&format!(
            "{name} is not in {}; its provider will not work from the {profile} profile",
            home.join(".env").display()
        ));
    }
    if lines.is_empty() {
        return Ok(());
    }
    if !env.is_empty() && !env.ends_with('\n') {
        env.push('\n');
    }
    for line in lines {
        env.push_str(line);
        env.push('\n');
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(&env_path)
        .with_context(|| format!("writing {}", env_path.display()))?;
    std::io::Write::write_all(&mut file, env.as_bytes())?;
    Ok(())
}

/// Whether Hermes replaces a session's instant title with one a model writes.
const TITLE_BY_MODEL: &str = "auxiliary.title_generation.model_upgrade_enabled";

/// Puts the root's entries into the profile's, where they win. Maps are merged
/// `depth` levels down; below that a root entry replaces the profile's whole.
fn merge(
    profile: &mut serde_json::Map<String, serde_json::Value>,
    root: &serde_json::Map<String, serde_json::Value>,
    depth: usize,
) {
    use serde_json::Value::Object;
    for (key, value) in root {
        match (profile.get_mut(key), value) {
            (Some(Object(mine)), Object(theirs)) if depth > 1 => merge(mine, theirs, depth - 1),
            _ => {
                profile.insert(key.clone(), value.clone());
            }
        }
    }
}

/// The `NAME=value` lines of `root_env` for the `names` that `profile_env`
/// lacks, and the names neither file has.
fn missing_env_lines<'a>(
    root_env: &'a str,
    profile_env: &str,
    names: &[&'a str],
) -> (Vec<&'a str>, Vec<&'a str>) {
    fn line<'e>(env: &'e str, name: &str) -> Option<&'e str> {
        env.lines().find(|line| {
            line.strip_prefix(name)
                .is_some_and(|rest| rest.starts_with('='))
        })
    }
    let mut lines = Vec::new();
    let mut missing = Vec::new();
    for &name in names {
        if line(profile_env, name).is_some() {
            continue;
        }
        match line(root_env, name) {
            Some(line) => lines.push(line),
            None => missing.push(name),
        }
    }
    (lines, missing)
}

/// Creates the profile unless it exists, and says whether it did. A directory
/// without a config.yaml is not a profile but stops Hermes from making one, so
/// an empty one is removed.
fn create_profile(home: &Path, profile: &str) -> Result<(PathBuf, bool)> {
    let dir = home.join("profiles").join(profile);
    if dir.is_dir() && !dir.join("config.yaml").exists() {
        std::fs::remove_dir(&dir)
            .with_context(|| format!("{} is not a profile; remove it", dir.display()))?;
    }
    let created = !dir.join("config.yaml").exists();
    if created {
        hermes(home, None, &["profile", "create", profile])?;
    }
    Ok((dir, created))
}

/// What a setup that failed part-way leaves behind. A profile this run created
/// is deleted again: half-made, it would answer as a stock Hermes agent under
/// the companion's name. One that was there before is kept, and running the
/// command again finishes it.
fn or_undo(home: &Path, profile: &str, created: bool, set_up: Result<()>) -> Result<()> {
    let Err(error) = set_up else {
        return Ok(());
    };
    if !created {
        return Err(error.context(format!(
            "the {profile} profile is only partly updated; run this again once the cause is fixed"
        )));
    }
    // On Windows the delete fails while the gateway has the profile's
    // extension loaded; the failed delete stops it serving the profile, and
    // after a restart nothing holds the file.
    let restart = if cfg!(windows) {
        "`hermes gateway restart`, then "
    } else {
        ""
    };
    Err(
        match hermes(home, None, &["profile", "delete", "--yes", profile]) {
            Ok(()) => error.context(format!(
                "setting up the {profile} profile failed, so the new profile was removed again"
            )),
            Err(delete) => error.context(format!(
                "setting up the {profile} profile failed and the half-made profile could not be \
                 removed ({delete:#}); remove it with {restart}`hermes profile delete {profile}`"
            )),
        },
    )
}

/// The platforms whose toolsets in the profile's `platform_toolsets` do not
/// list clanka yet: a new profile's stock toolbox, which becomes `[clanka]`
/// alone. A list that already has clanka was set by an earlier run, so it is
/// left as it is and a toolset added to it since (say `image_gen`) stays.
fn without_clanka(toolsets: Option<&serde_json::Value>) -> Vec<&'static str> {
    let has_clanka = |platform: &str| {
        toolsets
            .and_then(|t| t.get(platform)?.as_array())
            .is_some_and(|list| list.iter().any(|t| t == "clanka"))
    };
    PLATFORMS
        .into_iter()
        .filter(|platform| !has_clanka(platform))
        .collect()
}

/// Makes a Hermes profile that is one companion and nothing else: clanka's
/// tools are the only toolset on every platform, plus any you added to a
/// platform's list after the first run; Hermes's own memory, user
/// profile, coding brief, toolchain probe and agent-style guidance are off; the
/// terminal and Telegram notes are a line each; and SOUL.md is the persona. The
/// root's own providers, model aliases and their keys are shared with it, and
/// `runs` puts it on a model of its own.
/// Safe to run again, and the way to refresh SOUL.md after editing the persona.
pub fn profile(profile: &str, soul_path: &Path, runs: Runs) -> Result<()> {
    let soul = Soul::load(soul_path)?;
    let soul_path = dunce::canonicalize(soul_path)
        .with_context(|| format!("resolving {}", soul_path.display()))?;
    let home = home()?;
    let source = home.join("plugins").join("clanka");
    if !source.join(EXTENSION).is_file() {
        let installer = if cfg!(windows) {
            r"hermes\install.ps1"
        } else {
            "hermes/install.sh"
        };
        bail!(
            "no clanka plugin at {}; run {installer} first",
            source.display()
        );
    }
    let (dir, created) = create_profile(&home, profile)?;
    or_undo(
        &home,
        profile,
        created,
        set_up_companion(&home, profile, &dir, &source, &soul, &soul_path, runs),
    )?;
    // Above the row: `refresh` has more profiles to do.
    clanka::ui::success(&format!(
        "Profile {profile} is {}: hermes -p {profile} chat",
        soul.traits.name
    ));
    status::summary(&format!("Profile {profile} is {}", soul.traits.name));
    Ok(())
}

/// What a companion's profile runs on, for its replies and its memory alike.
/// What is `None` stays as the profile has it, which on a new profile is the
/// root's. The model writes the memory too: `ctx.llm` is the profile's active
/// model. The effort is set twice, since Hermes gives a plugin's model call
/// none of the profile's: for the replies, and for the plugin's memory task.
/// Without one here, a memory task that has none takes the replies'.
#[derive(Debug, Clone, Copy, Default)]
pub struct Runs<'a> {
    /// The Hermes provider the model is asked at.
    pub provider: Option<&'a str>,
    /// The model, as that provider names it.
    pub model: Option<&'a str>,
    pub effort: Option<Effort>,
}

/// Where Hermes keeps the effort a profile's models think at, and the efforts
/// set for one model each, which win over it.
const EFFORT: &str = "agent.reasoning_effort";
const EFFORT_BY_MODEL: &str = "agent.reasoning_overrides";
/// Where Hermes keeps the effort of the auxiliary task the plugin writes
/// memory through (`MEMORY_TASK` in hermes/clanka/__init__.py).
const MEMORY_EFFORT: &str = "auxiliary.clanka_memory.reasoning_effort";

/// The effort as `hermes config set` takes it. It reads `none` as an empty
/// value, which Hermes takes for no choice at all, so no thinking is `false`.
fn effort_value(effort: Effort) -> &'static str {
    match effort {
        Effort::None => "false",
        effort => effort.as_str(),
    }
}

/// Puts the profile on the model `runs` names.
fn set_model(home: &Path, profile: &str, runs: Runs) -> Result<()> {
    let h = |args: &[&str]| hermes(home, Some(profile), args);
    let get = |key: &str| -> Result<Option<String>> {
        let value = config_get(home, Some(profile), key)?;
        Ok(value
            .as_ref()
            .and_then(|v| v.as_str())
            .filter(|v| !v.is_empty())
            .map(str::to_owned))
    };
    if let Some(provider) = runs.provider {
        let before = get("model.provider")?;
        h(&["config", "set", "model.provider", provider])?;
        // Hermes drops the endpoint the provider before left in the profile
        // when it knows it for another's, and keeps one it can't place (a
        // proxy, a machine on the network): the new provider's model and key
        // then go there, and it says so only on output nobody sees here.
        let moved = before.is_none_or(|before| !before.eq_ignore_ascii_case(provider));
        if moved && let Some(url) = get("model.base_url")? {
            clanka::ui::warning(&format!(
                "the {profile} profile still has model.base_url {url} from before, so \
                 {provider}'s model and key go there; if that is not {provider}'s endpoint, \
                 run `hermes -p {profile} config unset model.base_url` and the same for \
                 model.api_mode"
            ));
        }
    }
    if let Some(model) = runs.model {
        h(&["config", "set", "model.default", model])?;
    }
    let Some(effort) = runs.effort else {
        return memory_follows_replies(home, profile);
    };
    h(&["config", "set", EFFORT, effort_value(effort)])?;
    h(&["config", "set", MEMORY_EFFORT, effort_value(effort)])?;
    let by_model = config_get(home, Some(profile), EFFORT_BY_MODEL)?;
    if let Some(model) = get("model.default")?
        && by_model.is_some_and(|efforts| efforts.get(&model).is_some())
    {
        clanka::ui::warning(&format!(
            "{EFFORT_BY_MODEL} sets an effort for {model} in the {profile} profile, and \
             Hermes uses that one for its replies instead of --effort; memory is written \
             at --effort"
        ));
    }
    Ok(())
}

/// Gives the memory task the effort the profile's replies have, unless it has
/// one of its own: an effort set by hand, or before the plugin had the task,
/// is otherwise one memory is not written at.
fn memory_follows_replies(home: &Path, profile: &str) -> Result<()> {
    use serde_json::Value;
    // As `hermes config set` takes it back. Empty or null is no choice.
    let level = |key: &str| -> Result<Option<String>> {
        Ok(match config_get(home, Some(profile), key)? {
            Some(Value::Bool(false)) => Some(effort_value(Effort::None).to_owned()),
            Some(Value::String(level)) => match level.trim() {
                "" => None,
                // A `none` written into the file is no thinking, and `config
                // set` would store it back as nothing.
                level if level.eq_ignore_ascii_case("none") => {
                    Some(effort_value(Effort::None).to_owned())
                }
                level => Some(level.to_owned()),
            },
            _ => None,
        })
    };
    let Some(effort) = level(EFFORT)? else {
        return Ok(());
    };
    if level(MEMORY_EFFORT)?.is_none() {
        hermes(
            home,
            Some(profile),
            &["config", "set", MEMORY_EFFORT, &effort],
        )?;
    }
    Ok(())
}

/// Everything `profile` does to the profile once it exists.
fn set_up_companion(
    home: &Path,
    profile: &str,
    dir: &Path,
    source: &Path,
    soul: &Soul,
    soul_path: &Path,
    runs: Runs,
) -> Result<()> {
    // A profile sees only its own plugins directory. The extension is renamed
    // into place: a running gateway keeps its mapped copy of the old file, and
    // rewriting that in place would crash it on its next call.
    let plugin = dir.join("plugins").join("clanka");
    std::fs::create_dir_all(&plugin)?;
    for file in ["plugin.yaml", "__init__.py"] {
        std::fs::copy(source.join(file), plugin.join(file))?;
    }
    crate::upgrade::replace(&source.join(EXTENSION), &plugin.join(EXTENSION))?;

    // After the root's providers are in: one of them may be the one named.
    share_providers(home, profile, dir)?;
    set_model(home, profile, runs)?;
    let h = |args: &[&str]| hermes(home, Some(profile), args);
    h(&["plugins", "enable", "clanka"])?;
    let soul_str = soul_path
        .to_str()
        .context("the soul path is not valid UTF-8")?;
    h(&["config", "set", SOUL_SETTING, soul_str])?;
    let toolsets = config_get(home, Some(profile), "platform_toolsets")?;
    for platform in without_clanka(toolsets.as_ref()) {
        h(&[
            "config",
            "set",
            &format!("platform_toolsets.{platform}"),
            "[clanka]",
        ])?;
    }
    for (key, value) in [
        ("tools.tool_search.enabled", "off"),
        ("memory.memory_enabled", "false"),
        ("memory.user_profile_enabled", "false"),
        ("agent.coding_context", "off"),
        ("agent.environment_probe", "false"),
        ("agent.task_completion_guidance", "false"),
        ("agent.parallel_tool_call_guidance", "false"),
        ("agent.bot_mode_protocol", "false"),
        // A photo goes to the model as it is, and a model without vision says
        // so. For a model Hermes doesn't know, it would otherwise send a
        // description, or (the desktop app) only a note to look at it with
        // vision_analyze, a tool a companion doesn't have.
        ("model.supports_vision", "true"),
        // Hermes swaps a hook's context over 10,000 characters for its first
        // and last 500 and a file path. A companion's first turn carries more
        // than that, memory and lore, and the model went looking for the file.
        ("hooks.output_spill.enabled", "false"),
        ("platform_hints.cli.replace", CLI_HINT),
        ("platform_hints.telegram.replace", TELEGRAM_HINT),
        ("platform_hints.api_server.replace", API_HINT),
        // `/sleep` hands the goodnight to the companion as a `zz` message.
        ("plugins.entries.clanka.allow_gateway_injection", "true"),
    ] {
        h(&["config", "set", key, value])?;
    }
    std::fs::write(dir.join("SOUL.md"), format!("{}\n", soul.persona()))?;
    Ok(())
}

/// Makes the Nightshade profile: an agent with the terminal and file tools and
/// nothing else, whose SOUL.md is hermes/nightshade/SOUL.md with the path of
/// this binary filled in, so it can run `clanka` to write, lint and wire a
/// companion. The root's own providers, model aliases and their keys are shared
/// with it. Safe to run again. Without `model` the Hermes default stays.
pub fn nightshade(profile: &str, model: Option<&str>) -> Result<()> {
    let clanka = std::env::current_exe().context("finding this binary's path")?;
    let clanka = clanka
        .to_str()
        .context("this binary's path is not valid UTF-8")?;
    let home = home()?;
    let (dir, created) = create_profile(&home, profile)?;
    or_undo(
        &home,
        profile,
        created,
        set_up_nightshade(&home, profile, &dir, model, clanka),
    )?;
    clanka::ui::success(&format!(
        "Profile {profile} is Nightshade: hermes -p {profile} chat"
    ));
    status::summary(&format!("Profile {profile} is Nightshade"));
    Ok(())
}

/// Everything `nightshade` does to the profile once it exists.
fn set_up_nightshade(
    home: &Path,
    profile: &str,
    dir: &Path,
    model: Option<&str>,
    clanka: &str,
) -> Result<()> {
    share_providers(home, profile, dir)?;
    let h = |args: &[&str]| hermes(home, Some(profile), args);
    if let Some(model) = model {
        h(&["config", "set", "model.default", model])?;
    }
    for platform in ["cli", "telegram", "discord", "slack", "whatsapp", "signal"] {
        h(&[
            "config",
            "set",
            &format!("platform_toolsets.{platform}"),
            "[terminal, file]",
        ])?;
    }
    for (key, value) in [
        ("tools.tool_search.enabled", "off"),
        ("memory.memory_enabled", "false"),
        ("memory.user_profile_enabled", "false"),
        ("agent.coding_context", "off"),
        ("agent.task_completion_guidance", "false"),
        ("agent.parallel_tool_call_guidance", "false"),
        ("platform_hints.cli.replace", CLI_HINT),
        ("platform_hints.telegram.replace", TELEGRAM_HINT),
    ] {
        h(&["config", "set", key, value])?;
    }
    std::fs::write(
        dir.join("SOUL.md"),
        NIGHTSHADE.replace("@CLANKA@", &shell_word(clanka)),
    )?;
    Ok(())
}

/// This binary's path as the agent types it in its terminal, a POSIX shell
/// everywhere (Git's bash on Windows): forward slashes, quoted as Python's
/// `shlex.quote` does, which Hermes uses for paths.
fn shell_word(path: &str) -> String {
    let path = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let safe = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if !path.is_empty() && path.chars().all(safe) {
        path
    } else {
        format!("'{}'", path.replace('\'', r#"'"'"'"#))
    }
}

/// Brings every profile clanka set up to the plugin in the root's
/// `plugins/clanka`, the only copy `hermes/install.sh` replaces: a profile
/// runs its own. A profile with a soul in its clanka settings is a companion's
/// and gets what `profile` does, on the model it has; one whose SOUL.md opens as Nightshade's does
/// gets what `nightshade` does, on the model it has. Any other is left alone.
/// A profile that fails is named and the rest are still done. With `restart`,
/// whatever has the plugin loaded is then restarted, since it runs the build
/// it loaded until it is.
pub fn refresh(restart: bool) -> Result<()> {
    let home = home()?;
    let profiles = home.join("profiles");
    let mut names: Vec<String> = std::fs::read_dir(&profiles)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| profiles.join(name).join("config.yaml").exists())
        .collect();
    names.sort();
    let mut refreshed = 0;
    let mut failed = Vec::new();
    status::phase("Refreshing the Hermes profiles");
    for (done, name) in names.iter().enumerate() {
        status::progress(done, names.len());
        let result = config_get(&home, Some(name), SOUL_SETTING).and_then(|soul| {
            match soul.as_ref().and_then(|soul| soul.as_str()) {
                Some(soul) => profile(name, Path::new(soul), Runs::default()).map(|()| true),
                None if is_nightshade(&profiles.join(name)) => {
                    nightshade(name, None).map(|()| true)
                }
                None => Ok(false),
            }
        });
        match result {
            Ok(true) => refreshed += 1,
            Ok(false) => {}
            Err(error) => {
                clanka::ui::error("error: ", &format!("profile {name}: {error:#}"));
                failed.push(name.as_str());
            }
        }
    }
    status::quiet();
    if refreshed == 0 && failed.is_empty() {
        clanka::ui::print(&format!(
            "No profile under {} was set up by clanka; \
             `clanka hermes profile <profile> <soul.md>` makes one.",
            profiles.display()
        ));
    } else if refreshed > 0 && restart {
        restart_gateway(&home)?;
    } else if refreshed > 0 {
        clanka::ui::print(
            "A gateway that already loaded clanka runs the old build until it restarts.",
        );
    }
    if !failed.is_empty() {
        bail!("could not refresh {}", failed.join(", "));
    }
    let profiles = if refreshed == 1 {
        "profile"
    } else {
        "profiles"
    };
    status::summary(&format!("{refreshed} {profiles} refreshed"));
    Ok(())
}

/// Whether the profile's SOUL.md opens with the line Nightshade's does. A
/// companion of that name has a soul in its settings and is found by that.
fn is_nightshade(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("SOUL.md"))
        .is_ok_and(|soul| soul.lines().next() == NIGHTSHADE.lines().next())
}

/// Whether the clanka plugin is installed for Hermes on this machine: the
/// extension under the root's `plugins/clanka`, where `hermes/install.sh`
/// puts it and every profile copies it from.
pub fn plugin_installed() -> bool {
    home().is_ok_and(|home| {
        home.join("plugins")
            .join("clanka")
            .join(EXTENSION)
            .is_file()
    })
}

/// The running `hermes-gateway*` and `hermes-serve*` systemd user units, the
/// backend included since it loads the plugin too. None where systemd does
/// not run them.
fn gateway_units() -> Vec<String> {
    Command::new("systemctl")
        .args(["--user", "list-units", "--type=service", "--state=active"])
        .args(["--plain", "--no-legend", "hermes-gateway*", "hermes-serve*"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The command that restarts what has the plugin loaded, and what it names.
/// Under systemd, the units themselves: `hermes gateway restart` there also
/// rewrites the unit file, which a unit Hermes did not install, such as Home
/// Manager's, must be spared. Anywhere else, launchd included, `hermes
/// gateway restart`, with `asked_first` its `--yes --detach`: it then cuts
/// live sessions without asking and starts the gateway in the background.
fn restart_command(home: &Path, asked_first: bool) -> (Command, Vec<String>) {
    let units = gateway_units();
    if units.is_empty() {
        let mut command = Command::new(program());
        command
            .args(["gateway", "restart"])
            .env("HERMES_HOME", home);
        if asked_first {
            command.args(["--yes", "--detach"]);
        }
        return (command, vec!["hermes gateway".to_owned()]);
    }
    let mut command = Command::new("systemctl");
    command.args(["--user", "restart"]).args(&units);
    (command, units)
}

/// `clanka hermes refresh`'s restart: on the terminal, where `hermes gateway
/// restart` asks first while a session is live.
fn restart_gateway(home: &Path) -> Result<()> {
    let (mut command, restarting) = restart_command(home, false);
    status::phase("Restarting the gateway");
    // `hermes gateway restart` has the terminal, and may ask before it goes on.
    status::quiet();
    clanka::ui::print(&format!("Restarting {}", restarting.join(" and ")));
    let status = command.status().context("restarting the gateway")?;
    if !status.success() {
        bail!("the gateway was not restarted ({status}); it still runs the old build");
    }
    Ok(())
}

/// `clanka hermes restart` and `hermes.restart`: restarts what has the plugin
/// loaded, already asked for, so no terminal is needed and nothing is
/// printed; a live session is cut. Answers what it restarted, or Hermes's
/// own words on why it did not.
pub fn restart() -> Result<Vec<String>> {
    let (mut command, restarted) = restart_command(&home()?, true);
    let output = command
        .stdin(Stdio::null())
        .output()
        .context("restarting the gateway; is hermes on PATH?")?;
    if !output.status.success() {
        bail!(
            "{} was not restarted ({}):\n{}{}",
            restarted.join(" and "),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(restarted)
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
    fn the_plugin_writes_memory_through_the_task_whose_effort_is_set() {
        let plugin = include_str!("../../../hermes/clanka/__init__.py");
        let task = MEMORY_EFFORT
            .strip_prefix("auxiliary.")
            .and_then(|key| key.strip_suffix(".reasoning_effort"))
            .unwrap();
        assert!(plugin.contains(&format!("MEMORY_TASK = \"{task}\"")));
    }

    #[test]
    fn a_profile_directory_resolves_to_the_root_above_it() {
        assert_eq!(
            root(PathBuf::from("/h/.hermes/profiles/nightshade")),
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
    fn a_profile_gets_the_root_keys_it_lacks() {
        let root = "A_KEY=1\nB_KEY=2\nB_KEY_2=x\n";
        let profile = "# comment\nB_KEY=mine\n";
        let (lines, missing) =
            missing_env_lines(root, profile, &["A_KEY", "B_KEY", "C_KEY", "B_KEY_"]);
        assert_eq!(lines, ["A_KEY=1"]);
        assert_eq!(missing, ["C_KEY", "B_KEY_"]);
    }

    #[test]
    fn the_roots_entries_win_and_the_profile_keeps_its_own() {
        let object = |v: serde_json::Value| v.as_object().unwrap().clone();
        let root = object(serde_json::json!({
            "custom": { "glm": { "supports_reasoning": false } },
        }));
        let profile = serde_json::json!({
            "custom": {
                "glm": { "supports_reasoning": true, "context_window": 8192 },
                "llava": { "supports_vision": true },
            },
            "openrouter": { "x": {} },
        });

        // Model overrides: only the setting the root names changes.
        let mut deep = object(profile.clone());
        merge(&mut deep, &root, 3);
        assert_eq!(
            serde_json::Value::Object(deep),
            serde_json::json!({
                "custom": {
                    "glm": { "supports_reasoning": false, "context_window": 8192 },
                    "llava": { "supports_vision": true },
                },
                "openrouter": { "x": {} },
            })
        );

        // Providers and aliases: the root's entry replaces the profile's whole.
        let mut shallow = object(profile);
        merge(&mut shallow, &root, 1);
        assert_eq!(
            serde_json::Value::Object(shallow),
            serde_json::json!({
                "custom": { "glm": { "supports_reasoning": false } },
                "openrouter": { "x": {} },
            })
        );
    }

    #[test]
    fn a_rerun_keeps_toolsets_added_next_to_clanka() {
        // A new profile: every platform still has Hermes's stock toolbox.
        assert_eq!(without_clanka(None), PLATFORMS);
        let toolsets = serde_json::json!({
            "cli": ["clanka"],
            "telegram": ["clanka", "image_gen"],
            "discord": ["hermes-discord"],
            "slack": "clanka-ish",
        });
        let reset = without_clanka(Some(&toolsets));
        assert!(!reset.contains(&"cli") && !reset.contains(&"telegram"));
        assert!(reset.contains(&"discord") && reset.contains(&"slack"));
        assert_eq!(reset.len(), PLATFORMS.len() - 2);
    }

    #[test]
    fn the_plugin_is_versioned_with_the_workspace() {
        let manifest = include_str!("../../../hermes/clanka/plugin.yaml");
        let version = format!("version: \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(
            manifest.lines().any(|line| line == version),
            "hermes/clanka/plugin.yaml should say {version}, as Cargo.toml does"
        );
    }

    #[test]
    fn nightshade_soul_has_only_the_clanka_placeholder() {
        assert!(NIGHTSHADE.contains("@CLANKA@"));
        assert!(!NIGHTSHADE.contains("@ROOT@"));
    }

    #[test]
    fn the_agent_gets_a_path_its_shell_runs_whole() {
        assert_eq!(
            shell_word("/home/a_b/.local/bin/clanka-1.0+x@y=z,w%"),
            "/home/a_b/.local/bin/clanka-1.0+x@y=z,w%"
        );
        assert_eq!(shell_word("/Users/a b/clanka"), "'/Users/a b/clanka'");
        assert_eq!(shell_word("/Users/a(b)/clanka"), "'/Users/a(b)/clanka'");
        assert_eq!(shell_word("/Users/$b/clanka"), "'/Users/$b/clanka'");
        assert_eq!(
            shell_word("/Users/o'neil/clanka"),
            r#"'/Users/o'"'"'neil/clanka'"#
        );
        #[cfg(windows)]
        assert_eq!(
            shell_word(r"C:\Program Files\clanka\clanka.exe"),
            "'C:/Program Files/clanka/clanka.exe'"
        );
        #[cfg(windows)]
        assert_eq!(
            shell_word(r"C:\Users\ab\clanka.exe"),
            "C:/Users/ab/clanka.exe"
        );
    }
}
