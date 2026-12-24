//! `clanka-engine`: the commands the Blood `clanka` (cli/) leaves to Rust.

use anyhow::{Result, bail};
use clanka::setup;
use clanka::status::{self, Outcome};
use clap::builder::styling::Styles;
use clap::{Parser, Subcommand};
use std::ffi::OsString;
use std::process::ExitCode;

mod debug;
mod hermes;
mod upgrade;

/// Help in the colors the rest of clanka's output uses. clap leaves them out
/// when the help is piped or `NO_COLOR` is set.
const HELP: Styles = jfalava_ui_clap::HELP;

#[derive(Parser)]
#[command(
    name = "clanka",
    bin_name = "clanka",
    version,
    styles = HELP,
    about = "Long-term memory for chat companions",
    long_about = "Long-term memory for chat companions.\n\n\
        A companion is a soul.md (its persona and traits) plus a database of what \
        it remembers. Start with `clanka init`, edit the soul.md it prints, then talk with \
        the companion through `clanka chat` or serve it to an MCP host with `clanka mcp`.",
    after_long_help = "Files (Linux):\n  \
        ~/.config/clanka/souls/<id>.md   each companion's soul.md\n  \
        ~/.config/clanka/lore/           the world's lore (`clanka lore`)\n  \
        ~/.config/clanka/config.toml     the [model] chat and memory writing run on, and\n\
        \x20                                  optional [recall], [embedding], [session], [lore]\n\
        \x20                                  and [ui] settings\n  \
        ~/.local/share/clanka/           the databases and the embedding model\n\n\
        Files (Windows):\n  \
        %LOCALAPPDATA%\\clanka\\config\\    the souls, lore and config.toml, as in\n\
        \x20                                  ~/.config/clanka above\n  \
        %LOCALAPPDATA%\\clanka\\data\\      as ~/.local/share/clanka above\n\n\
        Environment:\n  \
        CLANKA_HOME=<dir>                <dir>/config and <dir>/data in place of the above\n  \
        CLANKA_PROGRAM_STATUS=0          don't send program status to the terminal (OSC 7501)\n  \
        NO_COLOR=1                       no colors\n\n\
        Every command explains itself: `clanka help <command>`, `clanka <command> help` or \
        `clanka <command> --help`."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Replace this clanka with the latest release on GitHub, and the Hermes plugin with it.
    ///
    /// Downloads the release for this machine (Linux on x86_64 or arm64, macOS on Apple
    /// Silicon), checks it against the release's SHA256SUMS and installs nothing that does
    /// not match. Then replaces this binary where it is. If the Hermes plugin is installed
    /// under ~/.hermes/plugins/clanka it is replaced too, as is the soul-writer skill under
    /// ~/.agents/skills/clanka-soul-writer if it is there; with both, Hermes's skills get a
    /// link to that skill if they have nothing of that name, since Hermes reads skills only
    /// from there. Then the new clanka runs `clanka hermes refresh`, which restarts the
    /// gateway. On a Mac, the clanka app in
    /// ~/Applications (or $CLANKA_APP_DIR) is replaced too, if it is there; a running app
    /// keeps the old version until it is reopened. The clanka inside the app (which the
    /// app's update banner runs) replaces its whole app, and the clanka in ~/.local/bin (or
    /// $CLANKA_BIN_DIR) if there is one. Does nothing when this is the latest
    /// release already. A release that changes the database schema moves each companion to
    /// it the first time it opens one, and older builds refuse the companion after that,
    /// which is why the plugin goes with the CLI.
    #[command(after_long_help = "Example:\n  \
        clanka upgrade\n  \
        clanka upgrade --no-restart")]
    Upgrade {
        /// Leave the Hermes gateway running the build it loaded.
        #[arg(long)]
        no_restart: bool,
    },
    /// Send sample program status, to see how a terminal shows it.
    ///
    /// Plays what real commands report to the terminal (OSC 7501 and the window title) on
    /// made-up work: nothing is read, written or asked of a model. Each report is also
    /// printed, so what the terminal shows can be told from what it was sent, and the live
    /// progress row is drawn as a real command draws it. Ctrl-C during a sample ends it as
    /// it ends a real command, on `idle`.
    #[command(after_long_help = "Example:\n  \
        clanka debug status progress\n  \
        clanka debug status chat --delay-ms 3000\n  \
        clanka debug status calls --end error")]
    Debug {
        #[command(subcommand)]
        command: DebugCommand,
    },
}

#[derive(Subcommand)]
enum DebugCommand {
    /// Play one sample of program status reports.
    ///
    /// Refuses to run where reports are off: when stderr is not a terminal, when TERM is
    /// `dumb`, or with CLANKA_PROGRAM_STATUS=0.
    #[command(after_long_help = "Example:\n  \
        clanka debug status progress\n  \
        clanka debug status chat --delay-ms 3000 --end idle")]
    Status {
        /// The reports to play.
        sample: debug::Sample,
        /// How the run ends.
        #[arg(long, default_value = "done")]
        end: debug::End,
        /// How long each report stays up, in milliseconds (at most 60000).
        #[arg(long, value_name = "MS", default_value_t = 1000,
            value_parser = clap::value_parser!(u64).range(0..=60000))]
        delay_ms: u64,
    },
}

/// `clanka <command> help` prints that command's help on every command, not
/// only on those with subcommands, so `clanka init help` explains init instead
/// of creating a companion named "help".
fn args(mut args: Vec<OsString>) -> Vec<OsString> {
    // `clanka help ...` is clap's own and already names a command.
    if args.len() > 2
        && args[1] != "help"
        && let Some(last) = args.last_mut()
        && last == "help"
    {
        *last = "--help".into();
    }
    args
}

fn main() -> ExitCode {
    let cli = Cli::parse_from(args(std::env::args_os().collect()));
    clanka::ui::start(setup::glyphs());
    let session = status::start("clanka", "CLANKA_PROGRAM_STATUS");
    if session.on_terminal() {
        stop_on_interrupt(session.clone());
    }
    match run(cli.command) {
        Ok(()) => {
            session.close(Outcome::Done);
            ExitCode::SUCCESS
        }
        Err(error) => {
            let why = format!("{error:#}");
            session.close(Outcome::Error(
                why.lines().next().unwrap_or_default().into(),
            ));
            clanka::ui::failure(&error);
            ExitCode::FAILURE
        }
    }
}

/// Ctrl-C reports `idle` on the way out: otherwise a terminal that doesn't see
/// the shell's next prompt would show clanka at work for good. It also takes
/// the live row off the screen, which would be left under the prompt.
fn stop_on_interrupt(session: status::Session) {
    // What a shell reports for a command Ctrl-C ended: 128 + SIGINT on Unix,
    // STATUS_CONTROL_C_EXIT on Windows.
    const INTERRUPTED: i32 = if cfg!(windows) {
        0xC000_013A_u32 as i32
    } else {
        130
    };
    let _ = ctrlc::set_handler(move || {
        session.close(Outcome::Idle);
        std::process::exit(INTERRUPTED);
    });
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Upgrade { no_restart } => upgrade::run(!no_restart),
        Command::Debug {
            command:
                DebugCommand::Status {
                    sample,
                    end,
                    delay_ms,
                },
        } => {
            let session = status::session();
            if !session.enabled() {
                bail!(
                    "program status is off here: it needs stderr on a terminal, a TERM other \
                     than `dumb`, and CLANKA_PROGRAM_STATUS other than 0"
                );
            }
            let delay = std::time::Duration::from_millis(delay_ms);
            // Each report is printed while its live row is up.
            let out = clanka::ui::Above(std::io::stdout().lock());
            debug::status(&session, sample, end, delay, out)
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use clap::error::ErrorKind;

    #[test]
    fn a_trailing_help_explains_every_command() {
        let parse = |line: &str| {
            let words = line.split(' ').map(Into::into).collect();
            super::Cli::try_parse_from(super::args(words)).map(|_| ())
        };
        for line in [
            "clanka upgrade help",
            "clanka debug help",
            "clanka help debug help",
        ] {
            let err = parse(line).expect_err(line);
            assert_eq!(err.kind(), ErrorKind::DisplayHelp, "{line}");
        }
    }
}
