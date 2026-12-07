//! Where the app finds `clanka rpc`: this Mac's `clanka` binary, the SSH
//! targets the app keeps in `machines.json`, and the `Host` names in
//! `~/.ssh/config` it offers when one is added.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The name of the machine the app runs on, always first in the sidebar.
pub const THIS_MAC: &str = "This Mac";

/// What a remote machine runs. `~/.local/bin` is where the installer puts
/// clanka, and a non-interactive SSH shell often leaves it off the PATH.
pub const REMOTE_RPC: &str = r#"PATH="$HOME/.local/bin:$PATH" exec clanka rpc"#;

/// How to get `clanka` where it is missing or too old to have `rpc`.
pub const INSTALL: &str = "curl -fsSL https://clanka.jfa.dev/install.sh | sh";

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The first `clanka` of: `$CLANKA_BIN`, one beside the app's own executable
/// (so `target/debug/clanka` serves a development build), `~/.local/bin`,
/// then each directory of `PATH`.
pub fn find_clanka(
    bin: Option<OsString>,
    exe: Option<PathBuf>,
    home: Option<PathBuf>,
    path: Option<OsString>,
) -> Option<PathBuf> {
    if let Some(bin) = bin.filter(|b| !b.is_empty()) {
        return Some(PathBuf::from(bin));
    }
    let beside = exe.and_then(|exe| exe.parent().map(|dir| dir.join("clanka")));
    let local = home.map(|home| home.join(".local/bin/clanka"));
    let on_path = path
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("clanka"))
        .collect::<Vec<_>>();
    beside
        .into_iter()
        .chain(local)
        .chain(on_path)
        .find(|candidate| candidate.is_file())
}

/// `clanka rpc` on this Mac.
pub fn local_command() -> Result<Command, String> {
    let clanka = find_clanka(
        std::env::var_os("CLANKA_BIN"),
        std::env::current_exe().ok(),
        home(),
        std::env::var_os("PATH"),
    )
    .ok_or_else(|| {
        format!(
            "The app cannot find clanka. It looks in $CLANKA_BIN, next to the app, in \
             ~/.local/bin and on the PATH. To install it, run `{INSTALL}`."
        )
    })?;
    let mut command = Command::new(clanka);
    command.arg("rpc");
    Ok(command)
}

/// `clanka rpc` on `target` over SSH. `BatchMode` makes SSH fail instead of
/// asking for a password or a host key nobody can answer. `path` is the login
/// shell's PATH, so the `ssh` run is the one a terminal runs, not launchd's
/// `/usr/bin/ssh`, which may not know the key types `~/.ssh/config` names.
pub fn remote_command(target: &str, path: Option<&str>) -> Command {
    let mut command = Command::new("ssh");
    command.args(["-o", "BatchMode=yes", target, REMOTE_RPC]);
    if let Some(path) = path {
        command.env("PATH", path);
    }
    command
}

/// Whether `target` can be handed to `ssh` as its destination: one word that
/// is not an option.
pub fn check_target(target: &str) -> Result<(), &'static str> {
    if target.is_empty() {
        Err("Type an SSH target, such as a Host from ~/.ssh/config or user@host.")
    } else if target.starts_with('-') {
        Err("A target cannot start with a dash.")
    } else if target.chars().any(char::is_whitespace) {
        Err("A target is one word, without spaces.")
    } else if target == THIS_MAC {
        Err("This Mac is always there.")
    } else {
        Ok(())
    }
}

/// The `Host` names of an ssh_config, in order and once each, without the
/// patterns (`*`, `?`, `!`), which name no one machine.
pub fn ssh_hosts(config: &str) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        let Some((keyword, rest)) = line.split_once(|c: char| c.is_whitespace() || c == '=') else {
            continue;
        };
        if !keyword.eq_ignore_ascii_case("host") {
            continue;
        }
        for name in rest.trim_start_matches(['=', ' ', '\t']).split_whitespace() {
            if name.starts_with('#') {
                break;
            }
            if !name.contains(['*', '?', '!']) && !hosts.iter().any(|h| h == name) {
                hosts.push(name.to_owned());
            }
        }
    }
    hosts
}

/// The `Host` names in `~/.ssh/config`, or none when it is not there.
pub fn read_ssh_hosts() -> Vec<String> {
    home()
        .and_then(|home| std::fs::read_to_string(home.join(".ssh/config")).ok())
        .map(|config| ssh_hosts(&config))
        .unwrap_or_default()
}

/// Where the app keeps its SSH targets.
pub fn machines_file() -> Option<PathBuf> {
    home().map(|home| home.join("Library/Application Support/clanka/app/machines.json"))
}

/// The SSH targets kept in `path`: a JSON array of strings. A file that is not
/// there or does not read keeps none.
pub fn load(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|target| check_target(target).is_ok())
        .collect()
}

pub fn save(path: &Path, targets: &[String]) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(targets).expect("strings serialize");
        std::fs::write(path, text + "\n")
    };
    write().map_err(|e| format!("Could not save {}: {e}", path.display()))
}

/// A string as a POSIX shell takes it in one piece: on macOS a soul.md is
/// under "Application Support".
pub fn shell_quote(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_hosts_are_the_names_and_not_the_patterns() {
        let config = "\
# Host commented
Host oci-box pi
  HostName 10.0.0.2
host=nas   # the NAS
Host *.internal !bad gate?
Host pi
Match host foo
";
        assert_eq!(ssh_hosts(config), ["oci-box", "pi", "nas"]);
    }

    #[test]
    fn a_path_with_a_space_is_quoted_and_a_quote_survives() {
        assert_eq!(shell_quote("/a/b-c_d.md"), "/a/b-c_d.md");
        assert_eq!(
            shell_quote("/Users/me/Library/Application Support/clanka/nova.md"),
            "'/Users/me/Library/Application Support/clanka/nova.md'"
        );
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn clanka_bin_wins_then_the_one_beside_the_app() {
        let dir = std::env::temp_dir().join(format!("clanka-app-find-{}", std::process::id()));
        let (debug, path) = (dir.join("debug"), dir.join("path"));
        for d in [&debug, &path] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("clanka"), "").unwrap();
        }
        let exe = Some(debug.join("clanka-app"));
        let on_path = Some(std::env::join_paths([&path]).unwrap());
        assert_eq!(
            find_clanka(Some("/x/clanka".into()), exe.clone(), None, on_path.clone()),
            Some(PathBuf::from("/x/clanka"))
        );
        assert_eq!(
            find_clanka(None, exe, None, on_path.clone()),
            Some(debug.join("clanka"))
        );
        assert_eq!(
            find_clanka(None, Some(dir.join("nowhere/app")), None, on_path),
            Some(path.join("clanka"))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
