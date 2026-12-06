//! A stand-in for `hermes` and `systemctl`, so the tests of `clanka hermes`
//! need no real Hermes and cannot reach one. `tests/hermes.rs` compiles it
//! with `rustc` and copies it into a test's `bin` under the name it plays;
//! `<name>.flavour` beside it picks how a `hermes` behaves:
//!
//! - `plain` makes and deletes profiles under `$HERMES_HOME`, has no config
//!   set, and cannot enable a plugin.
//! - `settled` answers `config get` from a profile's `soul` file (the soul
//!   setting) and any file named after the key, notes each `config set` in the
//!   profile's `sets` file and a gateway restart in `$HERMES_HOME/calls`.
//!
//! A `systemctl` lists the units in `$HERMES_HOME/units`, none without the
//! file, and notes anything else it is asked in `$HERMES_HOME/calls`.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let me = std::env::current_exe().unwrap();
    let home = PathBuf::from(std::env::var_os("HERMES_HOME").expect("HERMES_HOME"));
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let note = |file: PathBuf, line: String| {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .unwrap();
        writeln!(file, "{line}").unwrap();
    };
    if me.file_stem().unwrap() == "systemctl" {
        if args.iter().any(|arg| arg == "list-units") {
            if let Ok(units) = std::fs::read_to_string(home.join("units")) {
                print!("{units}");
            }
        } else {
            note(home.join("calls"), format!("systemctl {}", args.join(" ")));
        }
        return ExitCode::SUCCESS;
    }

    let flavour = std::fs::read_to_string(me.with_extension("flavour")).unwrap();
    let mut dir = home.clone();
    if args.first().map(String::as_str) == Some("-p") {
        dir = home.join("profiles").join(&args[1]);
        args.drain(..2);
    }
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or_default();
    match (flavour.trim(), arg(0), arg(1)) {
        ("plain", "profile", "create") => {
            let profile = home.join("profiles").join(arg(2));
            std::fs::create_dir_all(&profile).unwrap();
            std::fs::write(profile.join("config.yaml"), "").unwrap();
        }
        // `profile delete --yes <name>`
        ("plain", "profile", "delete") => {
            std::fs::remove_dir_all(home.join("profiles").join(arg(3))).unwrap();
        }
        ("plain", "config", "get") => {
            println!("Config key not set");
            return ExitCode::FAILURE;
        }
        ("plain", "plugins", "enable") => {
            eprintln!("no uv.lock");
            return ExitCode::FAILURE;
        }
        ("settled", "config", "get") => {
            let key = arg(2);
            let file = if key == "plugins.entries.clanka.settings.soul" {
                dir.join("soul")
            } else {
                dir.join(key)
            };
            match std::fs::read_to_string(file) {
                Ok(value) => print!("{value}"),
                Err(_) => {
                    println!("Config key not set");
                    return ExitCode::FAILURE;
                }
            }
        }
        ("settled", "config", "set") => note(dir.join("sets"), args[2..].join(" ")),
        ("settled", "gateway", "restart") => {
            note(home.join("calls"), "hermes gateway restart".to_owned());
        }
        _ => {}
    }
    ExitCode::SUCCESS
}
