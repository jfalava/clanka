//! `clanka-engine`: the commands the Blood `clanka` (cli/) leaves to Rust.

use anyhow::{Result, bail};
use clanka::setup;
use clanka::status::{self, Outcome};
use clap::builder::styling::Styles;
use clap::{Parser, Subcommand};
use std::ffi::OsString;
use std::path::PathBuf;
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
    /// Run companions on Hermes, a profile per companion.
    ///
    /// Needs the clanka plugin that hermes/install.sh (hermes\install.ps1 on Windows)
    /// installs under plugins/clanka in Hermes's root (~/.hermes, %LOCALAPPDATA%\hermes on
    /// Windows), and `hermes` on PATH. The commands drive the Hermes CLI
    /// and are safe to run again: they set the same values and rewrite the profile's
    /// SOUL.md. They work the same from a shell and from an agent's terminal inside Hermes.
    #[command(after_long_help = "Example:\n  \
        clanka hermes profile nova ~/.config/clanka/souls/<id>.md\n  \
        hermes -p nova chat\n  \
        clanka hermes refresh")]
    Hermes {
        #[command(subcommand)]
        command: HermesCommand,
    },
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

const SOUL_HELP: &str = "The companion's soul.md, as printed by `clanka init`";

#[derive(Subcommand)]
enum HermesCommand {
    /// Make a Hermes profile that is one companion and nothing else.
    ///
    /// clanka's tools are the only toolset on every platform, listed directly rather
    /// than behind Hermes's tool-search bridge; Hermes's own memory, user profile, coding
    /// brief, toolchain probe and agent-style guidance are off; the terminal and Telegram
    /// notes are a line each; clanka may send messages, so /sleep can say goodnight for
    /// the user; photos go to the model as images (`model.supports_vision`), not as a note
    /// to look at them with a tool the profile doesn't have; and SOUL.md is the persona.
    /// Each turn then carries the
    /// persona and the conversation instead of Hermes's whole toolbox: on Haiku the system
    /// prompt and tools went from about 19k tokens on a stock profile to about 1.2k. The
    /// root's own `providers:`, model aliases, reasoning overrides and `model_overrides`
    /// are copied in, as is `auxiliary.title_generation.model_upgrade_enabled` when the
    /// root has it off, and the keys those providers read are copied from ~/.hermes/.env
    /// into the profile's, since a profile loads only its own .env. Run it again after
    /// editing the persona to refresh SOUL.md; a toolset you added next to clanka on a
    /// platform (`hermes -p <profile>
    /// config set platform_toolsets.telegram '[clanka, image_gen]'`) is kept. A gateway
    /// already serving the profile re-reads its config on its own.
    ///
    /// A new profile runs on the root's model. --provider, --model and --effort put this
    /// companion on its own, for its replies and its memory alike. Hermes passes a
    /// plugin's model call none of the profile's effort, so --effort also sets it for the
    /// plugin's memory task (`auxiliary.clanka_memory.reasoning_effort`). Without the
    /// flags the profile keeps what it has, so running the command again never moves it;
    /// only a memory task with no effort takes the one the replies have.
    #[command(after_long_help = "Example:\n  \
        clanka hermes profile nova ~/.config/clanka/souls/<id>.md\n  \
        clanka hermes profile nova ~/.config/clanka/souls/<id>.md \\\n      \
        --provider anthropic --model claude-haiku-5-5 --effort low\n  \
        hermes -p nova chat")]
    Profile {
        /// The Hermes profile to make or refresh (lower case, one word).
        profile: String,
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        /// The model this companion runs on, as its provider names it; the one the
        /// profile has when unset.
        #[arg(long)]
        model: Option<String>,
        /// The Hermes provider that model is asked at (`model.provider`), when it is not
        /// the profile's.
        #[arg(long)]
        provider: Option<String>,
        /// How hard the model thinks, before a reply (`agent.reasoning_effort`) and when
        /// it writes memory; the profile's when unset. A model takes the levels it knows.
        #[arg(long, value_enum)]
        effort: Option<clanka::setup::Effort>,
    },
    /// Bring every profile clanka made up to the installed plugin, then restart the
    /// gateway.
    ///
    /// hermes/install.sh (hermes\install.ps1 on Windows) and `clanka upgrade` replace the
    /// plugin under plugins/clanka in Hermes's root and run this, because each profile runs a copy of its own and a running gateway keeps the build
    /// it loaded. A profile with a soul in its clanka settings gets what `clanka hermes
    /// profile` does with that soul, on the model and the effort it has, and its memory
    /// task takes the replies' effort when it has none of its own; any other profile is
    /// left alone, and one that is Nightshade, the soul-writing agent clanka no longer
    /// makes, is named with how to delete it. A profile that fails is named, the rest
    /// are still done, and the command fails. The restart is `systemctl --user restart` of the running hermes-gateway and hermes-serve
    /// units where systemd runs them, which interrupts live sessions without asking, and
    /// `hermes gateway restart` otherwise, which asks first.
    #[command(after_long_help = "Example:\n  \
        clanka hermes refresh\n  \
        clanka hermes refresh --no-restart")]
    Refresh {
        /// Leave the gateway running the build it loaded.
        #[arg(long)]
        no_restart: bool,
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
        Command::Hermes {
            command:
                HermesCommand::Profile {
                    profile,
                    soul,
                    model,
                    provider,
                    effort,
                },
        } => {
            status::phase(&format!("Setting up the {profile} profile"));
            let runs = hermes::Runs {
                provider: provider.as_deref(),
                model: model.as_deref(),
                effort,
            };
            hermes::profile(&profile, &soul, runs)
        }
        Command::Hermes {
            command: HermesCommand::Refresh { no_restart },
        } => hermes::refresh(!no_restart),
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
            "clanka hermes help",
            "clanka help hermes help",
        ] {
            let err = parse(line).expect_err(line);
            assert_eq!(err.kind(), ErrorKind::DisplayHelp, "{line}");
        }
    }
}
