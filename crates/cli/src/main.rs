//! `clanka`: set up companions, check their souls and serve them over MCP.

use anyhow::{Context, Result, bail};
use clanka::diagnostics::{Host, Log, Report, Upload, error_code};
use clanka::setup::{self, Config, Keys, Paths, SharedEmbedder};
use clanka::status::{self, Outcome};
use clanka_core::diagnostics::{Event, Recorder, ms_since};
use clanka_protocol::model::ModelFetched;
use clap::builder::styling::Styles;
use clap::{Parser, Subcommand};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod actions;
mod debug;
mod doctor;
mod hermes;
mod lore;
mod rpc;
mod soul;
mod tidy;
mod upgrade;

use doctor::DoctorCommand;
use soul::draft;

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
        A companion is a soul.md (its persona and traits) plus an encrypted database of what \
        it remembers. Start with `clanka init`, edit the soul.md it prints, then talk with \
        the companion through `clanka chat` or serve it to an MCP host with `clanka mcp`.",
    after_long_help = "Files (Linux):\n  \
        ~/.config/clanka/souls/<id>.md   each companion's soul.md\n  \
        ~/.config/clanka/lore/           the world's lore (`clanka lore`)\n  \
        ~/.config/clanka/config.toml     the [model] chat and memory writing run on, and\n\
        \x20                                  optional [recall], [embedding], [session], [lore],\n\
        \x20                                  [keys], [ui] and [diagnostics] settings\n  \
        ~/.local/share/clanka/           the databases, the embedding model and the\n\
        \x20                                  diagnostics log\n\n\
        Files (Windows):\n  \
        %LOCALAPPDATA%\\clanka\\config\\    the souls, lore, config.toml and keys, as in\n\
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
    /// Have a model write a soul. The other soul commands are the Blood `clanka`'s.
    Soul {
        #[command(subcommand)]
        command: SoulCommand,
    },
    /// Delete a whole memory. The doctor's other tools are the Blood `clanka`'s.
    Doctor {
        #[command(subcommand)]
        command: DoctorCommand,
    },
    /// Talk with a companion in the terminal, on its [model].
    ///
    /// Needs a [model] section in ~/.config/clanka/config.toml (base_url, model and
    /// api_key_env, which names the environment variable holding the key). A
    /// [companions.<id>] section there puts one companion on a model, an effort or an
    /// endpoint of its own. Type a message
    /// and press Enter; each reply is remembered in the background. Send /sleep to end the
    /// conversation and turn it into memories, or send the soul's doctor_token to freeze
    /// the memory and quit without recording anything. Send /triage to see the companion's
    /// state and last diagnostics events, without any conversation text, and /lore to list or
    /// read the lore it may read (`/lore <id>`, `/lore strike <id> <line>`). Refuses to start
    /// if the persona changed since its memories were written, or if the lore it reads has
    /// an error `clanka lore lint` reports.
    ///
    /// Markers at the start of a message: `zz` says goodnight: the companion answers it
    /// and falls asleep, as on /sleep. `>>N` asks for a reply of about N paragraphs.
    /// `~~` starts a dream, ending the conversation first if one is going on: what you write is what
    /// happens to the companion, as "you", and it lives it without knowing it dreams. In a
    /// dream, `<<` shows it an echo of the past. It wakes when it chooses to, when the dream
    /// fills the session, or on /sleep or `zz`; only fragments and its mood stay, and at most one
    /// thing an echo showed that you had also written while it was awake. Leaving mid-dream
    /// keeps nothing of it. `>>`, `~~` and `<<` work with a space after them or without.
    /// Anywhere in a waking message, text between || and || is said out of the companion's
    /// earshot: it plays along without hearing it, and never keeps it.
    #[command(
        after_long_help = "Example:\n  clanka chat ~/.config/clanka/souls/<id>.md\n\n\
        A dream:\n  \
        you> ~~ You're standing in your mother's kitchen. It is too quiet.\n  \
        you> << >>3 Years ago, in this room, the judge reads the sentence aloud."
    )]
    Chat {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        #[arg(long, help = BUDGET_HELP)]
        budget: Option<usize>,
        #[arg(long, help = SESSION_TOKENS_HELP)]
        session_tokens: Option<usize>,
    },
    /// Serve a companion to an MCP host over stdio, for trying it out.
    ///
    /// The host does the talking and calls the tools: begin_turn before each reply, end_turn
    /// after it, recall to search memory on purpose, and sleep to end the conversation. The
    /// persona prompt tells the host's model how to use them. Memory is written by the
    /// [model] in ~/.config/clanka/config.toml, so set the host to the same model; without
    /// one, turns are recorded but never turned into memories and sleep is unavailable.
    /// stdout carries the MCP protocol; notes go to stderr.
    #[command(after_long_help = "Example, as an MCP server command:\n  \
        clanka mcp ~/.config/clanka/souls/<id>.md")]
    Mcp {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        #[arg(long, help = BUDGET_HELP)]
        budget: Option<usize>,
        #[arg(long, help = SESSION_TOKENS_HELP)]
        session_tokens: Option<usize>,
    },
    /// Serve this machine's companions to the clanka app, on stdin and stdout.
    ///
    /// The app starts it: as a child process for the companions on its own Mac, and as
    /// `ssh <machine> clanka rpc` for those on another machine, so it needs nothing but SSH
    /// and this binary there. It speaks JSON-RPC 2.0, one message per line, and runs until
    /// stdin closes. Nothing listens on a port: whoever can run it can already run every
    /// other clanka command as you. Not for typing at.
    #[command(after_long_help = "Example, as the app runs it:\n  ssh oci-box clanka rpc")]
    Rpc {
        /// The command of the Blood `clanka` (cli/) this serves: the run is noted as that
        /// command, once, and not as an `rpc`.
        #[arg(long, hide = true, value_name = "COMMAND")]
        cli: Option<String>,
        /// Serve the companion of this soul.md alone, wherever the file is.
        #[arg(long, hide = true, requires = "cli")]
        soul: Option<PathBuf>,
    },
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
    /// Print what the diagnostics log holds: how clanka has been running here, counted.
    ///
    /// clanka notes what it does in ~/.local/share/clanka/diagnostics.jsonl, one line of
    /// JSON per event: a command that ran, a companion opened, a turn begun and ended, a
    /// search of memory, each pass the model made over memory (reflection, sleep, waking)
    /// with its model calls, and what the Hermes plugin could not do. An event holds
    /// numbers, yes or no, and words clanka spells out itself (an error's kind, a tool's
    /// name), with when it was, the build, the front end, the process and the last eight
    /// characters of the companion's ID. It never holds what was said, a memory, a soul, a
    /// path or an error's text. Nothing is sent anywhere unless you set
    /// `[diagnostics.upload]` in config.toml (see `clanka diagnostics send`).
    ///
    /// The report counts the events per kind: how long each took (p50, p95 and the
    /// longest, in ms), how the other numbers spread and how often they were 0, how often
    /// each yes/no was yes, and how often each word came up, which is where the errors and
    /// the calls a model had refused are. `[diagnostics] enabled = false` in config.toml
    /// stops the notes; the log starts over at 8 MB, keeping the one before it as
    /// diagnostics.1.jsonl.
    #[command(after_long_help = "Example:\n  \
        clanka diagnostics\n  \
        clanka diagnostics --since 2d\n  \
        clanka diagnostics --json > report.json   # to attach to a bug report\n  \
        clanka diagnostics token --new\n  \
        clanka diagnostics send")]
    Diagnostics {
        #[command(subcommand)]
        command: Option<DiagnosticsCommand>,
        /// Only events from then on: 45m, 6h or 2d ago, or a time in UTC (2026-03-09 or
        /// 2026-03-09T14:30:05).
        #[arg(long, value_name = "WHEN")]
        since: Option<String>,
        /// Print the report as one JSON object.
        #[arg(long)]
        json: bool,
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
    /// Do the chores a running host doesn't notice, for a scheduler. `clanka help tidy` is
    /// cli/help.blood's.
    Tidy {
        /// Only this companion, and not the lore.
        #[arg(help = SOUL_HELP)]
        soul: Option<PathBuf>,
        /// For cron or launchd: write queued lore lines and compact, nothing else; write
        /// the report to tidy.log in the data directory and exit 0 whatever it found.
        #[arg(long, required = true)]
        unattended: bool,
    },
}

#[derive(Subcommand)]
enum DiagnosticsCommand {
    /// Send the events not sent yet to the endpoint config.toml names.
    ///
    /// Sending is off until you turn it on: put `[diagnostics.upload]` in config.toml with
    /// the `url` of an endpoint, and make or put away its token with `clanka diagnostics
    /// token` if it asks for one. The endpoint is yours, or one someone you trust runs for you. With it set,
    /// clanka also sends at the end of each conversation: when `chat` or `mcp` exits, and
    /// when a companion on Hermes falls asleep.
    ///
    /// A send is a POST of one JSON object per line (NDJSON), at most 500 lines a request,
    /// with `Authorization: Bearer <token>` when a token was put away. Each line is an event of the log as it is,
    /// plus `install` (a random name for this machine, made on the first send and kept in
    /// diagnostics.id beside the log), `os` and `arch`. clanka remembers how far it got in
    /// diagnostics.sent, so an event is sent once; when a request fails, it and everything
    /// after it go with the next send. An endpoint should take the same line twice without
    /// counting it twice: that happens when its answer is lost.
    #[command(after_long_help = "Example config.toml:\n  \
        [diagnostics.upload]\n  \
        url = \"https://diagnostics.example.com/v1/events\"\n\n\
        Then:\n  \
        clanka diagnostics token --new   # only for an endpoint that asks for one\n  \
        clanka diagnostics send")]
    Send,
    /// Make the token the endpoint asks for, put away one you were given, or drop it.
    ///
    /// The token is kept where the companions' database keys are: the system's key store
    /// (the Secret Service on Linux, the login keychain on macOS, Windows Credential Manager
    /// on Windows), or keys/diagnostics.token beside config.toml with
    /// `[keys] store = "file"`. It is never in config.toml.
    ///
    /// With --new, clanka makes the token itself and prints its SHA-256 hash. Give the hash
    /// to whoever runs the endpoint, so it knows the token when it comes. The hash says
    /// nothing else about the token, so it can go in an issue or an email; the token never
    /// leaves this machine except with a send. The endpoint in clanka's repository
    /// (ingest/) is told about tokens this way.
    ///
    /// Without --new, clanka reads a token the endpoint's owner gave you from standard
    /// input, one line. Typed at a terminal, the token shows as you paste it.
    ///
    /// Every send from then on carries the token as `Authorization: Bearer <token>` to
    /// whatever `url` `[diagnostics.upload]` names, so drop it before you point `url` at
    /// another endpoint. A new token replaces the one before it, which the endpoint then
    /// no longer hears from.
    ///
    /// On macOS the keychain asks before it gives the token to a program that did not
    /// store it: once after each `clanka upgrade`, and once for Hermes. Choose Always
    /// Allow. Until you do, the send at the end of a conversation gives up after four
    /// seconds, and the events go with a later send.
    #[command(after_long_help = "Example:\n  \
        clanka diagnostics token --new         # makes one, prints its hash\n  \
        clanka diagnostics token               # asks for one you were given\n  \
        clanka diagnostics token < token.txt\n  \
        clanka diagnostics token --clear")]
    Token {
        /// Make a new random token instead of reading one, and print its hash.
        #[arg(long, conflicts_with = "clear")]
        new: bool,
        /// Drop the token instead of reading one.
        #[arg(long)]
        clear: bool,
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

const BUDGET_HELP: &str = "Estimated tokens the memory context may use per turn, for this \
    companion; wins over [memory] tokens in config.toml (default 16000)";

const SESSION_TOKENS_HELP: &str = "Estimated tokens of conversation before the companion \
    tires, for this companion; wins over [session] tokens in config.toml (default 64000)";

impl Command {
    /// The command as diagnostics name it.
    fn name(&self) -> &'static str {
        match self {
            Self::Soul { command } => match command {
                SoulCommand::Draft { .. } => "soul draft",
            },
            Self::Doctor { command } => command.name(),
            Self::Chat { .. } => "chat",
            Self::Mcp { .. } => "mcp",
            Self::Rpc { .. } => "rpc",
            Self::Hermes { command } => match command {
                HermesCommand::Profile { .. } => "hermes profile",
                HermesCommand::Refresh { .. } => "hermes refresh",
            },
            Self::Upgrade { .. } => "upgrade",
            Self::Diagnostics {
                command: Some(DiagnosticsCommand::Send),
                ..
            } => "diagnostics send",
            Self::Diagnostics {
                command: Some(DiagnosticsCommand::Token { .. }),
                ..
            } => "diagnostics token",
            Self::Diagnostics { .. } => "diagnostics",
            Self::Debug { .. } => "debug status",
            Self::Tidy { .. } => "tidy",
        }
    }
}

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

#[derive(Subcommand)]
enum SoulCommand {
    /// `clanka help soul draft` is cli/help.blood's; with `--writer` it runs here, since the
    /// writer has the terminal.
    Draft {
        /// The companion's display name.
        name: String,
        /// Who the companion is, in a sentence or a paragraph; `clanka soul guide` says what to put in.
        #[arg(long)]
        brief: String,
        /// Most times the warnings go back to the model for a rewrite.
        #[arg(long, default_value_t = 2)]
        rounds: usize,
        /// A shell command that writes the body instead of the [model]: it reads the whole
        /// prompt on stdin and prints the body. Any model with a command line will do.
        #[arg(long, value_name = "COMMAND")]
        writer: Option<String>,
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
    // A config.toml that doesn't load is for the command that needs it to
    // report; until then the symbols are picked as if it said nothing, and
    // nothing is noted: whether it may be is in that file.
    let settings = Paths::get().and_then(|paths| {
        let config = Config::load(&paths)?;
        Ok((paths, config))
    });
    let glyphs = settings
        .as_ref()
        .map(|(_, config)| config.ui.glyphs)
        .unwrap_or_default();
    let log = match &settings {
        Ok((paths, config)) => Log::open(paths, config),
        Err(_) => Log::off(),
    };
    clanka::diagnostics::start(match cli.command {
        Command::Chat { .. } => Host::Chat,
        Command::Mcp { .. } => Host::Mcp,
        _ => Host::Cli,
    });
    clanka::ui::start(glyphs);
    let session = status::start("clanka", "CLANKA_PROGRAM_STATUS");
    if session.on_terminal() {
        stop_on_interrupt(session.clone());
    }
    let served = match &cli.command {
        Command::Rpc { cli, .. } => cli.clone().map(|command| &*command.leak()),
        _ => None,
    };
    let name = served.unwrap_or_else(|| cli.command.name());
    let started = std::time::Instant::now();
    let ran = run(cli.command);
    // Reading the log, or sending it, is not something to find in it.
    if !name.starts_with("diagnostics") {
        let (outcome, error) = match &ran {
            Ok(true) => ("ok", None),
            Ok(false) => ("found", None),
            Err(error) => ("error", Some(error_code(error))),
        };
        log.record(
            None,
            &Event::Command {
                name,
                ms: ms_since(started),
                outcome,
                error,
            },
        );
    }
    // The Blood `clanka` was told already, and says it.
    if served.is_some() {
        return ExitCode::SUCCESS;
    }
    match ran {
        Ok(true) => {
            session.close(Outcome::Done);
            ExitCode::SUCCESS
        }
        Ok(false) => {
            session.close(Outcome::Error(String::new()));
            ExitCode::FAILURE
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

/// Runs the command. `false` is one that worked and found something wrong: its
/// report is already printed and the exit status says the rest.
fn run(command: Command) -> Result<bool> {
    let paths = Paths::get()?;
    match command {
        Command::Soul {
            command:
                SoulCommand::Draft {
                    name,
                    brief,
                    rounds,
                    writer,
                },
        } => draft(&paths, &name, &brief, rounds, writer.as_deref()),
        Command::Doctor { command } => doctor::run(&paths, command),
        Command::Tidy { soul, .. } => {
            return tidy::run(&paths, soul);
        }
        Command::Rpc { cli: None, .. } => rpc::serve(paths),
        Command::Rpc { soul, .. } => return rpc::serve_command(paths, soul),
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
        Command::Chat {
            soul,
            budget,
            session_tokens,
        } => {
            let config = Config::load(&paths)?;
            if config.model_of(&soul)?.is_none() {
                bail!(
                    "no companion model configured; add a [model] section to {}",
                    paths.config_file().display()
                );
            }
            let (chat, writer) = open_pair(&paths, &soul, &config, budget, session_tokens)?;
            let log = config
                .diagnostics
                .enabled
                .then(|| clanka::diagnostics::Log::file(&paths));
            let chatted = clanka::chat::run(chat, writer.expect("a model is configured"), log);
            send_quietly(&paths, &config);
            chatted
        }
        Command::Mcp {
            soul,
            budget,
            session_tokens,
        } => {
            let config = Config::load(&paths)?;
            match &config.model_of(&soul)? {
                // stdout is the MCP channel; notes go to stderr.
                Some(m) => clanka::ui::log(&format!(
                    "clanka: memory is written by {} at {}. Set your MCP host to chat with the \
                     same model; clanka can't see which one it uses.",
                    m.model, m.base_url
                )),
                None => clanka::ui::log(&format!(
                    "clanka: no [model] in {}, so turns are recorded but never reflected on and \
                     sleep is unavailable.",
                    paths.config_file().display()
                )),
            }
            let (chat, writer) = open_pair(&paths, &soul, &config, budget, session_tokens)?;
            let served = clanka::mcp::serve(chat, writer);
            send_quietly(&paths, &config);
            served
        }
        Command::Diagnostics {
            command: None,
            since,
            json,
        } => report(&paths, since.as_deref(), json),
        Command::Diagnostics {
            command: Some(DiagnosticsCommand::Send),
            ..
        } => send(&paths),
        Command::Diagnostics {
            command: Some(DiagnosticsCommand::Token { new, clear }),
            ..
        } => token(&paths, new, clear),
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
    }?;
    Ok(true)
}

/// Two handles to one companion on the same model: one for the hot path and
/// one for reflection and sleep, so a slow reflection never blocks a turn.
/// The second is `None` without a model.
/// `budget` and `session_tokens`, the front end's own, win over config.toml's.
fn open_pair(
    paths: &Paths,
    soul: &Path,
    config: &Config,
    budget: Option<usize>,
    session_tokens: Option<usize>,
) -> Result<(clanka_core::Companion, Option<clanka_core::Companion>)> {
    let embedder = SharedEmbedder::load(paths)?;
    let model = config.model_of(soul)?;
    let mut chat = setup::open_to_talk(paths, soul, embedder.clone(), setup::llm(model.as_ref()))?;
    let mut writer = match &model {
        Some(m) => Some(setup::open(paths, soul, embedder, Some(m))?),
        None => None,
    };
    if let Some(tokens) = session_tokens {
        for c in std::iter::once(&mut chat).chain(writer.as_mut()) {
            c.set_session_tokens(tokens).context("--session-tokens")?;
        }
    }
    if let Some(tokens) = budget {
        chat.set_memory_tokens(tokens).context("--budget")?;
    }
    Ok((chat, writer))
}

/// `clanka diagnostics`: the diagnostics log, counted.
fn report(paths: &Paths, since: Option<&str>, json: bool) -> Result<()> {
    let config = Config::load(paths)?.diagnostics;
    let enabled = config.enabled;
    let file = Log::file(paths);
    // What a token is for is nobody else's to read: only where the log goes.
    let upload = config.upload.as_ref().map(|upload| upload.url.as_str());
    let unsent = match upload {
        Some(_) => Some(
            clanka::diagnostics::unsent(&file)
                .with_context(|| format!("reading {}", file.display()))?,
        ),
        None => None,
    };
    let since = since
        .map(|since| doctor::when(since, doctor::now()))
        .transpose()?;
    let report =
        Report::read(&file, since).with_context(|| format!("reading {}", file.display()))?;
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    if json {
        let all = serde_json::json!({
            "clanka": env!("CARGO_PKG_VERSION"),
            "os": os,
            "arch": arch,
            "enabled": enabled,
            "log": file,
            "upload": upload,
            "unsent": unsent,
            "report": report,
        });
        clanka::ui::print(&serde_json::to_string_pretty(&all)?);
        return Ok(());
    }
    clanka::ui::print(&format!(
        "clanka {} on {os} {arch}. Diagnostics are {}.",
        env!("CARGO_PKG_VERSION"),
        if enabled { "on" } else { "off" }
    ));
    clanka::ui::print(&format!("Log: {}", file.display()));
    match (upload, unsent) {
        (Some(url), Some(1)) => {
            clanka::ui::print(&format!("Sends to {url}: 1 event not sent yet."))
        }
        (Some(url), Some(unsent)) => {
            clanka::ui::print(&format!("Sends to {url}: {unsent} events not sent yet."))
        }
        _ => clanka::ui::print("Sent nowhere: there is no [diagnostics.upload] in config.toml."),
    }
    clanka::ui::print_lines(&report.text());
    Ok(())
}

/// `clanka diagnostics send`.
fn send(paths: &Paths) -> Result<()> {
    let config = Config::load(paths)?;
    let Some(upload) = Upload::load(paths, &config)? else {
        bail!(
            "sending is off: put [diagnostics.upload] with the endpoint's `url` in {} to turn \
             it on, and give `clanka diagnostics token` its token if it asks for one",
            paths.config_file().display()
        );
    };
    status::phase("Sending diagnostics");
    let sent = clanka::diagnostics::send(&Log::file(paths), &upload, None)?;
    status::quiet();
    let summary = match sent.events {
        0 => "Nothing to send: every event was sent already.".to_owned(),
        1 => format!("Sent 1 event to {}.", upload.url),
        events => format!("Sent {events} events to {}.", upload.url),
    };
    clanka::ui::success(&summary);
    status::summary(&summary);
    Ok(())
}

/// `clanka diagnostics token`: the token a send carries, made here or read,
/// put away with the keys, or dropped.
fn token(paths: &Paths, new: bool, clear: bool) -> Result<()> {
    use std::io::{BufRead, IsTerminal};
    let config = Config::load(paths)?;
    let keys = Keys::new(paths, &config);
    if clear {
        clanka::ui::success(match keys.forget_upload_token()? {
            true => "Dropped the upload token.",
            false => "There was no upload token to drop.",
        });
        return Ok(());
    }
    let token = if new {
        setup::random_hex(32)
    } else {
        let stdin = std::io::stdin();
        if stdin.is_terminal() {
            // Fallible, where `eprint!` would panic on a closed stderr.
            std::io::stderr().write_all(b"Token: ")?;
        }
        let mut line = String::new();
        stdin.lock().read_line(&mut line)?;
        line.trim().to_owned()
    };
    // What a header can carry, and what an endpoint would make.
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        bail!("a token is one word of letters, digits and marks; nothing was stored");
    }
    keys.store_upload_token(&token)?;
    let place = keys.upload_token_place();
    if new {
        clanka::ui::success(&format!("Stored a new upload token in {place}."));
        clanka::ui::note("Its hash, to give to whoever runs the endpoint (it is not the token):");
        // Alone on stdout's last line, for a script to take.
        clanka::ui::print(&clanka::diagnostics::token_hash(&token));
    } else {
        clanka::ui::success(&format!("Stored the upload token in {place}."));
    }
    if config.diagnostics.upload.is_none() {
        clanka::ui::note(
            "Nothing is sent yet: there is no [diagnostics.upload] with a `url` in config.toml.",
        );
    }
    Ok(())
}

/// The send at the end of a conversation. A send that fails costs nothing:
/// its events go with the next one.
fn send_quietly(paths: &Paths, config: &Config) {
    if let Err(error) = clanka::diagnostics::send_after_conversation(paths, config) {
        clanka::ui::note(&format!("clanka: diagnostics were not sent: {error:#}"));
    }
}

/// Makes sure of the embedding model config.toml names, with the download
/// in the terminal.
fn download_model(paths: &Paths) -> Result<ModelFetched> {
    let fetched = actions::embedding_download(paths, &announced, &mut |_, read, size| {
        status::bytes(read, size);
        true
    })?;
    // What the caller prints next is not this step's.
    status::quiet();
    Ok(fetched)
}

/// Downloads `url` to `path` and keeps it only if its SHA-256 is `sha256`.
fn download(url: &str, path: &Path, sha256: &str) -> Result<()> {
    announced(url, path, sha256, &mut |read, size| {
        status::bytes(read, size);
        true
    })
}

/// [`actions::fetch`], said in the terminal.
fn announced(
    url: &str,
    path: &Path,
    sha256: &str,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<()> {
    clanka::ui::note(&format!("Downloading {url}"));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    status::phase(&format!("Downloading {name}"));
    actions::fetch(url, path, sha256, progress)
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use clap::error::ErrorKind;

    /// The commands the app runs too, each as the `clanka rpc` method that does
    /// what it does. Those of the Blood `clanka` are not here: it has no way to
    /// do anything but over such a method.
    const IN_THE_APP: &[(&str, &str)] = &[("soul draft", "soul.draft"), ("tidy", "tidy")];

    /// The commands that stay in the terminal, with everything under them.
    const CLI_ONLY: &[&str] = &[
        "chat",
        "mcp",
        "debug",
        "diagnostics",
        "rpc",
        // Too easy to do by accident from a window.
        "doctor delete-all",
    ];

    /// The commands a later release brings to the app, with that release.
    /// Each leaves this list for `IN_THE_APP` with its rpc method.
    const LATER: &[(&str, u8)] = &[("upgrade", 4), ("hermes profile", 5), ("hermes refresh", 5)];

    /// Every command that runs something, as `parent child`.
    fn leaves(command: &clap::Command, prefix: &str, into: &mut Vec<String>) {
        let mut children = command
            .get_subcommands()
            .filter(|c| c.get_name() != "help")
            .peekable();
        if children.peek().is_none() {
            into.push(prefix.to_owned());
        }
        for child in children {
            let name = match prefix {
                "" => child.get_name().to_owned(),
                _ => format!("{prefix} {}", child.get_name()),
            };
            leaves(child, &name, into);
        }
    }

    #[test]
    fn every_command_is_in_the_app_or_says_why_not() {
        use clap::CommandFactory;
        let mut commands = Vec::new();
        leaves(&super::Cli::command(), "", &mut commands);
        let under =
            |command: &str, list: &str| command == list || command.starts_with(&format!("{list} "));
        for command in &commands {
            let homes = [
                IN_THE_APP.iter().any(|(c, _)| c == command),
                CLI_ONLY.iter().any(|c| under(command, c)),
                LATER.iter().any(|(c, _)| under(command, c)),
            ];
            assert_eq!(
                homes.iter().filter(|h| **h).count(),
                1,
                "`clanka {command}` needs a `clanka rpc` method in IN_THE_APP, or a place in \
                 CLI_ONLY or LATER, and only one"
            );
        }
        for (command, method) in IN_THE_APP {
            assert!(
                commands.contains(&command.to_string()),
                "no `clanka {command}`"
            );
            assert!(
                clanka_protocol::METHODS.contains(method),
                "`clanka {command}` has no `clanka rpc` method {method}"
            );
        }
    }

    #[test]
    fn a_trailing_help_explains_every_command() {
        let parse = |line: &str| {
            let words = line.split(' ').map(Into::into).collect();
            super::Cli::try_parse_from(super::args(words)).map(|_| ())
        };
        for line in [
            "clanka chat help",
            "clanka doctor delete-all help",
            "clanka rpc help",
            "clanka upgrade help",
            "clanka diagnostics help",
            "clanka soul help",
            "clanka help soul help",
        ] {
            let err = parse(line).expect_err(line);
            assert_eq!(err.kind(), ErrorKind::DisplayHelp, "{line}");
        }
        assert!(parse("clanka soul draft Mara --brief dry").is_ok());
        assert!(parse("clanka tidy --unattended").is_ok());
        assert!(
            parse("clanka tidy").is_err(),
            "the engine tidies only for a scheduler"
        );
        assert!(parse("clanka diagnostics --since 2d --json").is_ok());
        assert!(parse("clanka diagnostics send").is_ok());
        assert!(parse("clanka diagnostics token --clear").is_ok());
        assert!(parse("clanka diagnostics token --new").is_ok());
        assert!(parse("clanka diagnostics token --new --clear").is_err());
        let err = parse("clanka diagnostics send help").expect_err("send help");
        assert_eq!(err.kind(), ErrorKind::DisplayHelp);
    }
}
