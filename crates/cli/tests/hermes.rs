//! `clanka hermes profile` and `clanka hermes refresh` against a stand-in for
//! the `hermes` CLI, so no real Hermes is needed or touched.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

/// The extension's file name, as `clanka hermes` looks for it.
const EXTENSION: &str = if cfg!(windows) {
    "_clanka.pyd"
} else {
    "_clanka.abi3.so"
};

/// A Hermes root under `dir` with the clanka plugin installed, each file
/// holding "new".
fn hermes_home(dir: &Path) -> PathBuf {
    let home = dir.join("hermes");
    let plugin = home.join("plugins").join("clanka");
    std::fs::create_dir_all(&plugin).unwrap();
    for file in ["plugin.yaml", "__init__.py", EXTENSION] {
        std::fs::write(plugin.join(file), "new").unwrap();
    }
    home
}

/// `tests/hermes/stand_in.rs`, compiled once per run.
fn compiled_stand_in() -> &'static Path {
    static STAND_IN: OnceLock<PathBuf> = OnceLock::new();
    STAND_IN.get_or_init(|| {
        let out = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("stand_in{}", std::env::consts::EXE_SUFFIX));
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/hermes/stand_in.rs");
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let compiled = Command::new(rustc)
            .args(["--edition", "2024", "-o"])
            .arg(&out)
            .arg(&source)
            .output()
            .unwrap();
        assert!(compiled.status.success(), "{compiled:?}");
        out
    })
}

/// Puts the stand-in in `bin` as `name`; a `hermes` behaves as `flavour`
/// says (see `tests/hermes/stand_in.rs`).
fn stand_in(bin: &Path, name: &str, flavour: Option<&str>) {
    std::fs::create_dir_all(bin).unwrap();
    let program = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(compiled_stand_in(), &program).unwrap();
    if let Some(flavour) = flavour {
        std::fs::write(program.with_extension("flavour"), flavour).unwrap();
    }
}

/// Nova's soul.md in `dir`.
fn soul(dir: &Path) -> PathBuf {
    let soul = dir.join("soul.md");
    std::fs::write(
        &soul,
        format!(
            "+++\nid = \"{}\"\nname = \"Nova\"\ncontrariness = 0.5\npersistence = 0.5\n\
             time_sense = false\nrecall_window = 2\ndrift = 0.3\ntired_at = 0.7\n\
             sleep_at = 0.9\npushback_window = 20\ndoctor_token = \"0123456789abcdef0123\"\n\
             +++\n# Nova\n",
            uuid::Uuid::now_v7()
        ),
    )
    .unwrap();
    soul
}

/// `clanka hermes args…` with only the stand-ins in `dir/bin` on PATH.
fn clanka_hermes(dir: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_clanka-engine"))
        .arg("hermes")
        .args(args)
        .env("HERMES_HOME", home)
        .env("CLANKA_HOME", dir.join("clanka"))
        .env("HOME", dir)
        // Only the stand-ins, so a real Hermes on this machine is never run.
        .env("PATH", dir.join("bin"))
        .output()
        .unwrap()
}

#[test]
fn hermes_profile_that_fails_removes_only_a_profile_it_made() {
    let dir = tempfile::tempdir().unwrap();
    let home = hermes_home(dir.path());
    stand_in(&dir.path().join("bin"), "hermes", Some("plain"));
    let soul = soul(dir.path());
    let run = || {
        let output = clanka_hermes(
            dir.path(),
            &home,
            &["profile", "nova", soul.to_str().unwrap()],
        );
        assert!(!output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let profile = home.join("profiles").join("nova");

    // The run made the profile, so the failure takes it away again.
    let error = run();
    assert!(error.contains("no uv.lock"), "{error}");
    assert!(error.contains("removed again"), "{error}");
    assert!(!profile.exists());

    // A profile that was there before stays.
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "").unwrap();
    let error = run();
    assert!(error.contains("no uv.lock"), "{error}");
    assert!(error.contains("partly updated"), "{error}");
    assert!(profile.join("config.yaml").exists());
}

#[test]
fn hermes_off_path_is_run_from_where_its_installer_puts_it() {
    let dir = tempfile::tempdir().unwrap();
    let home = hermes_home(dir.path());
    let installed = if cfg!(windows) {
        home.join("bin")
    } else {
        dir.path().join(".local").join("bin")
    };
    stand_in(&installed, "hermes", Some("plain"));
    // PATH is an empty directory.
    std::fs::create_dir_all(dir.path().join("bin")).unwrap();
    let soul = soul(dir.path());

    let output = clanka_hermes(
        dir.path(),
        &home,
        &["profile", "nova", soul.to_str().unwrap()],
    );
    // Only the stand-in answers this way: it made the profile and refused the plugin.
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("no uv.lock"), "{error}");
    assert!(error.contains("removed again"), "{error}");
}

#[test]
fn hermes_refresh_updates_the_profiles_clanka_made_and_restarts_what_runs_them() {
    let dir = tempfile::tempdir().unwrap();
    let home = hermes_home(dir.path());
    stand_in(&dir.path().join("bin"), "hermes", Some("settled"));
    stand_in(&dir.path().join("bin"), "systemctl", None);
    let soul = soul(dir.path());
    let read = |path: &Path| std::fs::read_to_string(path).unwrap();
    let profile = |name: &str| {
        let profile = home.join("profiles").join(name);
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("config.yaml"), "").unwrap();
        profile
    };
    // A companion on the build before this one, someone's own profile, and
    // Nightshade, which clanka no longer makes, under another name.
    let nova = profile("nova");
    let extension = nova.join("plugins").join("clanka").join(EXTENSION);
    std::fs::create_dir_all(extension.parent().unwrap()).unwrap();
    std::fs::write(&extension, "old").unwrap();
    std::fs::write(nova.join("soul"), format!("{:?}\n", soul.to_str().unwrap())).unwrap();
    let other = profile("other");
    std::fs::write(other.join("SOUL.md"), "mine").unwrap();
    let scribe = profile("scribe");
    std::fs::write(scribe.join("SOUL.md"), "# Nightshade\nold").unwrap();
    let calls = home.join("calls");

    let output = clanka_hermes(dir.path(), &home, &["refresh", "--no-restart"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(read(&extension), "new");
    assert!(read(&nova.join("SOUL.md")).starts_with("# Nova"));
    assert_eq!(read(&other.join("SOUL.md")), "mine");
    assert!(!other.join("plugins").exists());
    assert_eq!(read(&scribe.join("SOUL.md")), "# Nightshade\nold");
    let warning = String::from_utf8(output.stderr).unwrap();
    assert!(
        warning.contains("hermes profile delete scribe"),
        "{warning}"
    );
    assert!(!warning.contains("profile other"), "{warning}");
    assert!(!calls.exists());

    // Without systemd units it is Hermes that restarts the gateway.
    let output = clanka_hermes(dir.path(), &home, &["refresh"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(read(&calls), "hermes gateway restart\n");

    // Units that systemd runs are restarted by systemd, and only those.
    std::fs::write(
        home.join("units"),
        "hermes-gateway.service loaded active running Hermes gateway\n\
         hermes-serve.service   loaded active running Hermes backend\n",
    )
    .unwrap();
    std::fs::remove_file(&calls).unwrap();
    let output = clanka_hermes(dir.path(), &home, &["refresh"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        read(&calls),
        "systemctl --user restart hermes-gateway.service hermes-serve.service\n"
    );

    // A profile whose soul is gone fails the command and stops nothing else.
    let gone = profile("gone");
    std::fs::write(gone.join("soul"), "\"/nowhere/soul.md\"\n").unwrap();
    std::fs::write(&extension, "old").unwrap();
    let output = clanka_hermes(dir.path(), &home, &["refresh", "--no-restart"]);
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("could not refresh gone"), "{error}");
    assert_eq!(read(&extension), "new");
}

#[test]
fn hermes_refresh_gives_the_memory_task_the_reply_effort_unless_it_has_one() {
    const REPLIES: &str = "agent.reasoning_effort";
    const MEMORY: &str = "auxiliary.clanka_memory.reasoning_effort";
    let dir = tempfile::tempdir().unwrap();
    let home = hermes_home(dir.path());
    stand_in(&dir.path().join("bin"), "hermes", Some("settled"));
    let soul = soul(dir.path());
    // A companion's profile whose config has these keys, as `config get` prints them.
    let profile = |name: &str, config: &[(&str, &str)]| {
        let profile = home.join("profiles").join(name);
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("config.yaml"), "").unwrap();
        std::fs::write(
            profile.join("soul"),
            format!("{:?}\n", soul.to_str().unwrap()),
        )
        .unwrap();
        for (key, value) in config {
            std::fs::write(profile.join(key), format!("{value}\n")).unwrap();
        }
        profile
    };
    // What the refresh set the memory task's effort to.
    let memory = |profile: &Path| -> Vec<String> {
        let sets = std::fs::read_to_string(profile.join("sets")).unwrap();
        (sets.lines())
            .filter_map(|line| line.strip_prefix(MEMORY).map(|v| v.trim().to_owned()))
            .collect()
    };
    // An empty effort is no choice, so the replies' is taken.
    let thinker = profile("thinker", &[(REPLIES, "\"xhigh\""), (MEMORY, "\"\"")]);
    // No thinking, both ways it is written: `config set` reads `none` as nothing.
    let quick = profile("quick", &[(REPLIES, "\"none\"")]);
    let quicker = profile("quicker", &[(REPLIES, "false")]);
    let own = profile("own", &[(REPLIES, "\"high\""), (MEMORY, "\"low\"")]);
    let plain = profile("plain", &[]);
    let unset = profile("unset", &[(REPLIES, "null")]);

    let output = clanka_hermes(dir.path(), &home, &["refresh", "--no-restart"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(memory(&thinker), ["xhigh"]);
    assert_eq!(memory(&quick), ["false"]);
    assert_eq!(memory(&quicker), ["false"]);
    for kept in [&own, &plain, &unset] {
        assert_eq!(memory(kept), [""; 0], "{}", kept.display());
    }
    // The replies' own effort is never set by a refresh.
    let sets = std::fs::read_to_string(thinker.join("sets")).unwrap();
    assert!(
        !sets.lines().any(|line| line.starts_with(REPLIES)),
        "{sets}"
    );
}
