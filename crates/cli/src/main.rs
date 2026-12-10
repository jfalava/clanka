//! `clanka`: set up companions, check their souls and serve them over MCP.

use anyhow::{Context, Result, bail};
use clanka::diagnostics::{Host, Log, Report, Upload, error_code};
use clanka::setup::{self, Config, Keys, Paths, SharedEmbedder};
use clanka::status::{self, Outcome};
use clanka_core::diagnostics::{Event, Recorder, ms_since};
use clanka_core::soul::Soul;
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
mod probe;
mod rpc;
mod soul;
mod tidy;
mod transfer;
mod upgrade;

use doctor::DoctorCommand;
use soul::{draft, fork, guide, persona_continue, persona_update, template_body};

/// Help in the colors the rest of clanka's output uses. clap leaves them out
/// when the help is piped or `NO_COLOR` is set.
const HELP: Styles = jfalava_ui_clap::HELP;

#[derive(Parser)]
#[command(
    name = "clanka",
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
    /// Create a new companion: a soul.md to edit, its database key and the embedding model.
    ///
    /// Downloads the embedding model if it is missing, then stores a random database key
    /// in the system's key store (the Secret Service on Linux, the login keychain on macOS,
    /// Windows Credential Manager on Windows) and writes a soul.md template under
    /// ~/.config/clanka/souls/ with a fresh ID and doctor token. A download that fails makes
    /// nothing. The database itself is created the first time the companion opens. Prints
    /// the soul.md path that every other command takes.
    ///
    /// On a machine with no key store, put `[keys]` and `store = "file"` in
    /// ~/.config/clanka/config.toml first: the key then goes in ~/.config/clanka/keys/<id>.key,
    /// a file only you can read (mode 0600; on Windows only you, administrators and the system).
    #[command(after_long_help = "Example:\n  clanka init Nova\n  \
        clanka init Nova --from body.md     # a persona you or a model already wrote")]
    Init {
        /// The companion's display name.
        name: String,
        /// A Markdown persona body to use instead of the template; `-` reads stdin.
        /// The body should start at `# Name`; the frontmatter is added. Lint it after.
        #[arg(long, value_name = "FILE")]
        from: Option<PathBuf>,
    },
    /// Check or print a soul.md, or settle a change to its persona.
    ///
    /// The persona is the soul.md's Markdown body: who the companion is. Editing it makes
    /// chat, MCP and Hermes refuse the companion until you choose what its memories do:
    /// `continue`, `update` or `fork`; anything that has it open takes up the persona they
    /// settle on its next turn. Editing the frontmatter (traits such as drift or tired_at, or
    /// the doctor token) is not a persona change; it applies the next time the companion
    /// opens, so restart anything that has the companion open.
    #[command(after_long_help = "Example, after editing the persona:\n  \
        clanka soul lint ~/.config/clanka/souls/<id>.md\n  \
        clanka soul continue ~/.config/clanka/souls/<id>.md\n  \
        clanka hermes profile nova ~/.config/clanka/souls/<id>.md   # refresh its SOUL.md")]
    Soul {
        #[command(subcommand)]
        command: SoulCommand,
    },
    /// The doctor's tools for when a companion's memory goes wrong.
    ///
    /// Look first: `log` shows every write and `check-facts` the memories that claim things
    /// never said. To repair, freeze the companion: while it is frozen nothing writes to its
    /// memory, and `rollback`, `reinterpret` and `delete-all` refuse to run unless it is.
    /// Unfreeze when you are done. `delete` removes single memories and `reembed` moves the
    /// companion to another embedding model.
    #[command(after_long_help = "Example:\n  \
        clanka doctor log ~/.config/clanka/souls/<id>.md --since 6h\n  \
        clanka doctor freeze ~/.config/clanka/souls/<id>.md\n  \
        clanka doctor rollback ~/.config/clanka/souls/<id>.md --to 2026-03-09T14:30:05\n  \
        clanka doctor unfreeze ~/.config/clanka/souls/<id>.md")]
    Doctor {
        #[command(subcommand)]
        command: DoctorCommand,
    },
    /// Print what a companion remembers: mood, sections, open threads and every memory.
    ///
    /// Only reads the memory, so it is safe while a host has the companion open (a
    /// companion that was never opened gets its empty database first). For checking what a persona keeps from a conversation; `hermes/bench.sh` prints
    /// it after a scripted evening.
    #[command(after_long_help = "Example:\n  clanka memories ~/.config/clanka/souls/<id>.md")]
    Memories {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// Find the prose tics in replies: the shapes a model repeats.
    ///
    /// Reads each file as one reply (standard input without files) and prints the tics in
    /// it: a reveal after a denial, calling something the real or only one, a run of clipped
    /// fragments. They are guesses from a few words that miss four in ten of the reveals and
    /// half of the labels a reader would mark, and nearly every run of fragments, so one hit
    /// means little and the count over an evening is what to compare;
    /// `hermes/bench.sh` prints it.
    #[command(after_long_help = "Example:\n  clanka tics bench/nova/t*.txt\n  \
        pbpaste | clanka tics --json")]
    Tics {
        /// Files holding one reply each.
        replies: Vec<PathBuf>,
        /// Print the tics as one JSON array, an object per reply.
        #[arg(long)]
        json: bool,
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
    /// List the companions set up on this machine.
    ///
    /// One entry per soul.md under ~/.config/clanka/souls/: the name, the soul.md path every
    /// other command takes, the ID and how big its memory is. Opens no database.
    #[command(after_long_help = "Example:\n  clanka list")]
    List,
    /// Copy a companion into a new directory, to move it to another machine or keep a copy.
    ///
    /// Writes three files: soul.md, companion.db (a snapshot of the encrypted database,
    /// safe to take while the companion is in use) and key, the database key in plain
    /// text. Whoever has the directory can read every memory, so move it over a channel
    /// you trust and delete it afterwards. Changes nothing here (a companion that was never
    /// opened gets its empty database first). Needs no embedding model, so it also works
    /// after `[embedding] model` changed and before `clanka doctor reembed`.
    #[command(after_long_help = "Example:\n  \
        clanka export ~/.config/clanka/souls/<id>.md ~/nova-export\n  \
        scp -r ~/nova-export other-machine:   # then there: clanka import ~/nova-export")]
    Export {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        /// The directory to create; it must not exist yet.
        dir: PathBuf,
    },
    /// Set up the companion a `clanka export` directory holds.
    ///
    /// Stores its key (in the system's key store, or a key file with `[keys] store = "file"`
    /// in config.toml), then copies its database and soul.md into place and opens it once to
    /// check the key fits. Never overwrites: it refuses if a companion with that ID is
    /// already here. If its vectors came from another embedding model than this machine's
    /// config names, it says to run `clanka doctor reembed`.
    #[command(after_long_help = "Example:\n  clanka import ~/nova-export")]
    Import {
        /// A directory `clanka export` wrote.
        dir: PathBuf,
    },
    /// Print what one query brings up from memory, with the numbers behind the order.
    ///
    /// The same search a turn runs, on the query alone: relevance (how close the memory is
    /// to the query), the final score after level, age, mood and open threads, and the
    /// memory. For seeing why something does or doesn't come up before changing `[recall]`
    /// in config.toml. Only reads the memory: nothing is marked as recalled. (A companion
    /// that was never opened gets its empty database first.)
    #[command(after_long_help = "Example:\n  \
        clanka recall ~/.config/clanka/souls/<id>.md \"how was the concert\"")]
    Recall {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        /// What the user would say.
        query: String,
    },
    /// Measure recall over a file of queries and what each should bring up.
    ///
    /// The cases file is TOML, one [[case]] per query: `query`, `expect` (texts that must
    /// appear in a recalled memory or in the value of one of its facts, in any letter case)
    /// and `reject` (texts that must not); a case needs at least one of the two. Prints
    /// each case, then how many expected memories came up and their mean
    /// reciprocal rank; exits non-zero on a miss or an unwanted memory. Change a `[recall]`
    /// value in config.toml, run it again and compare. Only reads the memory.
    #[command(after_long_help = "Example cases.toml:\n  \
        [[case]]\n  \
        query = \"how was the concert\"\n  \
        expect = [\"Laura\", \"concert\"]\n  \
        reject = [\"dentist\"]\n\n\
        Then:\n  clanka eval ~/.config/clanka/souls/<id>.md cases.toml\n\n\
        [recall] in config.toml takes limit, seared_limit, min_relevance, min_score, \
        fts_weight, mood_weight, thread_boost, faint_half_life, normal_half_life, vivid_floor \
        and level_weights; `clanka recall` prints the limits in use.")]
    Eval {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        /// The TOML file of cases.
        cases: PathBuf,
    },
    /// Serve this machine's companions to the clanka app, on stdin and stdout.
    ///
    /// The app starts it: as a child process for the companions on its own Mac, and as
    /// `ssh <machine> clanka rpc` for those on another machine, so it needs nothing but SSH
    /// and this binary there. It speaks JSON-RPC 2.0, one message per line, and runs until
    /// stdin closes. Nothing listens on a port: whoever can run it can already run every
    /// other clanka command as you. Not for typing at.
    #[command(after_long_help = "Example, as the app runs it:\n  ssh oci-box clanka rpc")]
    Rpc,
    /// Download the embedding model config.toml names, if it is not here yet.
    ///
    /// Files already here are checked against the expected checksums, and any that is
    /// missing or damaged (an interrupted download) is fetched again.
    ///
    /// The model turns text into the vectors recall searches. The default is a small
    /// English one (about 23 MB); `[embedding] model = "multilingual"` in config.toml picks
    /// a multilingual one (about 250 MB) for companions that talk in other languages, and
    /// `model = "nomic"` a larger English one (about 550 MB) that recalls better. A
    /// companion keeps the model its vectors were built with: after changing the setting,
    /// run this, then `clanka doctor reembed` on each companion.
    ///
    /// `[embedding] duplicate_similarity` (above 0, at most 1; 0.92 unless set, 0.87 with
    /// nomic) is how alike a new memory and one already kept must be for the new one to be
    /// refused as a copy. Models spread similar texts differently, so it may need changing
    /// with the model.
    #[command(after_long_help = "Example:\n  clanka embedding")]
    Embedding,
    /// Run companions on Hermes: a profile per companion, and Nightshade, the agent that
    /// interviews you and makes one.
    ///
    /// Needs the clanka plugin that hermes/install.sh (hermes\install.ps1 on Windows)
    /// installs under plugins/clanka in Hermes's root (~/.hermes, %LOCALAPPDATA%\hermes on
    /// Windows), and `hermes` on PATH. The commands drive the Hermes CLI
    /// and are safe to run again: they set the same values and rewrite the profile's
    /// SOUL.md. They work the same from a shell and from an agent's terminal inside Hermes.
    #[command(after_long_help = "Example:\n  \
        clanka hermes profile nova ~/.config/clanka/souls/<id>.md\n  \
        hermes -p nova chat\n  \
        clanka hermes nightshade --model claude-opus-5-5\n  \
        hermes -p nightshade chat\n  \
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
    /// ~/.agents/skills/clanka-soul-writer if it is there, and the new clanka runs `clanka
    /// hermes refresh`, which restarts the gateway. On a Mac, the clanka app in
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
    /// Write the world's lore and keep what companions add to it in check.
    ///
    /// Lore is shared reference for a story world: how magic works, the layout of a
    /// house, a disease. Each entry is a Markdown file in the lore directory (`lore/`
    /// beside `souls/`, or `[lore] dir` in config.toml) whose text is yours and is never
    /// rewritten by clanka. A companion reads the entries its soul.md grants (`lore =
    /// ["moonrot", "ashford/"]`, a trailing / for a whole directory); one opens when you
    /// name it in a message, when the companion's model calls read_lore, or with `/lore
    /// <id>` in chat and Hermes. Companions add lines beside your text in the entry's
    /// ledger: what they did in the story, and notes they chose to share, each labelled by
    /// how they know it, which clanka works out from your words. You strike what you don't
    /// want; nothing else ever removes a line. With git installed, the lore directory is a
    /// git repository and every change is a commit.
    #[command(after_long_help = "Example:\n  \
        clanka lore new moonrot --title \"The moonrot\"\n  \
        clanka lore edit moonrot\n  \
        clanka lore show moonrot\n  \
        clanka lore strike moonrot 3fa9c2d1")]
    Lore {
        #[command(subcommand)]
        command: lore::LoreCommand,
    },
    /// Look over every companion and the lore for routine chores, and do the safe ones.
    ///
    /// By default it only reports. For each companion: soul lint warnings, vectors from an
    /// embedding model config.toml no longer names, a persona changed since its memories
    /// were written, a freeze left on, facts never said (`clanka doctor check-facts`), a
    /// conversation open for days, nights that ended but were never slept on, lore lines
    /// waiting in its outbox, and how much of its database is free space. For the lore:
    /// what `clanka lore lint` calls an error, lines that repeat their writer's own,
    /// stubs nobody wrote, entries due a new digest, and lines by companions not on this
    /// machine. Each finding says the command that settles it.
    ///
    /// `--apply` does what needs no model and no decision: rebuilds stale vectors, writes
    /// queued lore lines and compacts the databases. `--sleep` sleeps on the nights left,
    /// on the companion's model. `--strike-repeats` strikes the repeated lines; nothing
    /// else strikes. A database another process is writing to, such as the Hermes
    /// gateway's, is skipped and said so. Exits non-zero while something is left for you.
    ///
    /// `--unattended` is for a scheduler: it writes queued lore lines and compacts, which a
    /// running host doesn't notice, but leaves vectors to rebuild for you, since a host
    /// still on the old model fails every turn until it restarts. It never sleeps or
    /// strikes, writes its report to tidy.log in the data directory (the last run's only)
    /// instead of printing it, and exits 0 whatever it found.
    #[command(after_long_help = "Example:\n  \
        clanka tidy\n  \
        clanka tidy --apply\n  \
        clanka tidy ~/.config/clanka/souls/<id>.md --apply --sleep\n  \
        30 4 * * * $HOME/.local/bin/clanka tidy --unattended   # crontab: cron's PATH lacks it")]
    Tidy {
        /// Only this companion, and not the lore.
        #[arg(help = SOUL_HELP)]
        soul: Option<PathBuf>,
        /// Rebuild stale vectors, write queued lore lines and compact the databases.
        #[arg(long)]
        apply: bool,
        /// Sleep on nights that ended but were never slept on (model calls).
        #[arg(long)]
        sleep: bool,
        /// Strike every lore line that repeats one of its writer's own.
        #[arg(long)]
        strike_repeats: bool,
        /// For cron or launchd: write queued lore lines and compact, nothing else; write
        /// the report to tidy.log in the data directory and exit 0 whatever it found.
        #[arg(long, conflicts_with_all = ["apply", "sleep", "strike_repeats"])]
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
            Self::Init { .. } => "init",
            Self::Soul { command } => match command {
                SoulCommand::Lint { .. } => "soul lint",
                SoulCommand::Guide => "soul guide",
                SoulCommand::Draft { .. } => "soul draft",
                SoulCommand::Persona { .. } => "soul persona",
                SoulCommand::Continue { .. } => "soul continue",
                SoulCommand::Update { .. } => "soul update",
                SoulCommand::Fork { .. } => "soul fork",
            },
            Self::Doctor { command } => command.name(),
            Self::Memories { .. } => "memories",
            Self::Tics { .. } => "tics",
            Self::Chat { .. } => "chat",
            Self::Mcp { .. } => "mcp",
            Self::List => "list",
            Self::Export { .. } => "export",
            Self::Import { .. } => "import",
            Self::Recall { .. } => "recall",
            Self::Eval { .. } => "eval",
            Self::Embedding => "embedding",
            Self::Rpc => "rpc",
            Self::Hermes { command } => match command {
                HermesCommand::Profile { .. } => "hermes profile",
                HermesCommand::Nightshade { .. } => "hermes nightshade",
                HermesCommand::Refresh { .. } => "hermes refresh",
                HermesCommand::Restart => "hermes restart",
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
            Self::Lore { command } => command.name(),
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
    /// Make the Nightshade profile: an agent that interviews you about the companion you
    /// want, writes its soul.md, lints it and wires it in with `clanka hermes profile`.
    ///
    /// It is the soul-writer skill as a person to talk to. The terminal and file tools are
    /// all it has, and hermes/nightshade/SOUL.md is the whole of what it knows, with the
    /// path of this binary filled in. The root's own `providers:`, model aliases and their
    /// keys are shared with it, so `/model <alias>` works in its chat. Without --model it
    /// runs on the Hermes default; a stronger model interviews better and the session is
    /// short.
    #[command(after_long_help = "Example:\n  \
        clanka hermes nightshade --model claude-opus-5-5\n  \
        hermes -p nightshade chat")]
    Nightshade {
        /// The Hermes profile to make or refresh.
        #[arg(long, default_value = "nightshade")]
        profile: String,
        /// The model it runs on, as Hermes names it; the Hermes default when unset.
        #[arg(long)]
        model: Option<String>,
    },
    /// Bring every profile clanka made up to the installed plugin, then restart the
    /// gateway.
    ///
    /// hermes/install.sh (hermes\install.ps1 on Windows) and `clanka upgrade` replace the
    /// plugin under plugins/clanka in Hermes's root and run this, because each profile runs a copy of its own and a running gateway keeps the build
    /// it loaded. A profile with a soul in its clanka settings gets what `clanka hermes
    /// profile` does with that soul, on the model and the effort it has, and its memory
    /// task takes the replies' effort when it has none of its own; one whose SOUL.md
    /// is Nightshade's gets what `clanka hermes nightshade` does, on the model it has; any
    /// other profile is left alone. A
    /// profile that fails is named, the rest are still done, and the command fails. The
    /// restart is `systemctl --user restart` of the running hermes-gateway and hermes-serve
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
    /// Restart the Hermes gateway, so it opens every companion again as it is on disk.
    ///
    /// For after `clanka doctor restore`, or a `clanka doctor reembed` that changed the
    /// model: until then a gateway that had the companion open answers nothing from it. It
    /// restarts every companion's conversations on this machine, and cuts any that are
    /// live without asking. Under systemd it is `systemctl --user restart` of the running
    /// hermes-gateway and hermes-serve units; anywhere else `hermes gateway restart --yes
    /// --detach`. Refused where the clanka plugin is not installed.
    Restart,
}

#[derive(Subcommand)]
enum SoulCommand {
    /// Check a soul.md for errors and say what the persona costs.
    ///
    /// Fails if the frontmatter or the persona does not parse. Warns, without failing, when
    /// a TODO from the template is still there, when there are no core values, when a core
    /// value is too vague to defend, when the persona repeats a prose tic the companion would
    /// copy (a reveal after a denial, a maxim to end a voice line, clipped fragments) or asks
    /// for one ("you speak in images"), or when the persona is long enough to crowd every
    /// turn. A tic seen once is a note, which needs no change: the shapes are guessed from a
    /// few words, and one such sentence is how people talk.
    /// Prints the estimated tokens the persona adds to each chat turn and each memory write.
    /// Changes nothing.
    #[command(
        after_long_help = "Example:\n  clanka soul lint ~/.config/clanka/souls/<id>.md\n  \
        clanka soul lint --json --strict body.md   # in a script or an agent loop"
    )]
    Lint {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
        /// Print the report as one JSON object instead of text.
        #[arg(long)]
        json: bool,
        /// Exit non-zero while there are warnings, not only on errors.
        #[arg(long)]
        strict: bool,
    },
    /// Print the guide to writing a soul, for you or for a model that will write one.
    ///
    /// The same text as the `clanka-soul-writer` skill under skills/ in the repository: what
    /// a good body looks like, what each trait does, a checklist and a short example. Pipe it
    /// to any model as its instructions, then `clanka init <Name> --from` what it wrote.
    #[command(after_long_help = "Example:\n  clanka soul guide | less")]
    Guide,
    /// Have a model write a soul from a short brief, lint it and create the companion.
    ///
    /// Sends the guide and your brief to the [model] in ~/.config/clanka/config.toml, or to
    /// the --writer command, takes the body it writes, runs the lint, and sends the warnings
    /// back for another try up to --rounds times. Then creates the companion as `clanka init
    /// --from` would and prints the lint report. The persona is a draft: read it before
    /// anyone talks to it.
    #[command(after_long_help = "Examples:\n  \
        clanka soul draft Mara --brief \"a night-shift radiographer in a coastal town, dry, kind\"\n  \
        clanka soul draft Mara --brief \"$(cat brief.md)\" \\\n      \
        --writer 'hermes chat -Q -m claude-opus-5-5 --query-file -'\n\n\
        `clanka soul guide` says what a brief should hold (section \"The brief\").")]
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
    /// Print the persona without its frontmatter, for a host's own persona file.
    ///
    /// Use it to fill a persona file such as Hermes's SOUL.md. The frontmatter is left out
    /// because it holds the doctor token, which must never reach the model. Changes nothing.
    #[command(
        after_long_help = "Example:\n  clanka soul persona ~/.config/clanka/souls/<id>.md > SOUL.md"
    )]
    Persona {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// Accept an edited persona and keep every memory as it was felt.
    ///
    /// Old memories stay as they were written under the old persona; new ones are written
    /// under the new one. Instant, and calls no model. Does nothing if the persona did not
    /// change.
    #[command(after_long_help = "Example:\n  clanka soul continue ~/.config/clanka/souls/<id>.md")]
    Continue {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// Accept an edited persona and have the companion re-read its memories under it.
    ///
    /// Needs the [model] in ~/.config/clanka/config.toml. Freezes writes, accepts the
    /// persona, then asks the model to re-interpret every active memory that cites what was
    /// said, in batches, from the transcript. Seared memories never change. Unfreezes when
    /// it is done, unless the companion was frozen before. If it fails, the persona is
    /// already accepted and the companion stays frozen: run it again to retry, or `clanka
    /// doctor unfreeze` to keep the memories as they are. Takes a model call per batch.
    /// Does nothing if the persona did not change and the companion is not frozen.
    #[command(after_long_help = "Example:\n  clanka soul update ~/.config/clanka/souls/<id>.md")]
    Update {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
    },
    /// Start a new companion from this soul.md and archive the old one.
    ///
    /// Archives the companion's database, which keeps everything but becomes read-only for
    /// good, then gives the soul.md a new ID and a new database key in the system's key store.
    /// The next open starts the new companion with no memories, under the soul.md as it is
    /// now. Nothing is deleted. Works whether or not the persona changed; if it stops
    /// halfway, run it again.
    #[command(after_long_help = "Example:\n  clanka soul fork ~/.config/clanka/souls/<id>.md")]
    Fork {
        #[arg(help = SOUL_HELP)]
        soul: PathBuf,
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
    let name = cli.command.name();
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
        Command::Init { name, from } => {
            let body = match from {
                None => template_body(&name),
                Some(path) if path == Path::new("-") => std::io::read_to_string(std::io::stdin())?,
                Some(path) => std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?,
            };
            let created = actions::init(&paths, &name, Some(&body), &mut || {
                download_model(&paths).map(drop)
            })?;
            let (soul, id) = (created.soul, created.id);
            clanka::ui::success(&format!("Created {name} ({id})."));
            status::summary(&format!("Created {name}"));
            clanka::ui::print(&format!("Edit the persona: {soul}"));
            clanka::ui::print(&format!("Then try it: clanka chat {soul}"));
            Ok(())
        }
        Command::Soul {
            command: SoulCommand::Lint { soul, json, strict },
        } => {
            let report = actions::soul_lint(&paths, &Soul::load(&soul)?);
            if json {
                clanka::ui::print(&serde_json::to_string_pretty(&report)?);
            } else {
                clanka::ui::print_lines(&soul::lint_text(
                    &report,
                    &soul,
                    clanka::ui::lines(clanka::ui::look().out),
                ));
            }
            if strict && !report.warnings.is_empty() {
                return Ok(false);
            }
            Ok(())
        }
        Command::Soul {
            command: SoulCommand::Guide,
        } => {
            clanka::ui::print(guide());
            Ok(())
        }
        Command::Soul {
            command:
                SoulCommand::Draft {
                    name,
                    brief,
                    rounds,
                    writer,
                },
        } => draft(&paths, &name, &brief, rounds, writer.as_deref()),
        Command::Soul {
            command: SoulCommand::Persona { soul },
        } => {
            clanka::ui::print(&Soul::load(&soul)?.persona());
            Ok(())
        }
        Command::Soul {
            command: SoulCommand::Continue { soul },
        } => persona_continue(&paths, &soul),
        Command::Soul {
            command: SoulCommand::Update { soul },
        } => persona_update(&paths, &soul),
        Command::Soul {
            command: SoulCommand::Fork { soul },
        } => fork(&paths, &soul),
        Command::Doctor { command } => doctor::run(&paths, command),
        Command::List => transfer::list(&paths),
        Command::Export { soul, dir } => transfer::export(&paths, &soul, &dir),
        Command::Import { dir } => transfer::import(&paths, &dir),
        Command::Recall { soul, query } => probe::recall(&paths, &soul, &query),
        Command::Eval { soul, cases } => return probe::eval(&paths, &soul, &cases),
        Command::Lore { command } => return lore::run(&paths, command),
        Command::Tidy {
            soul,
            apply,
            sleep,
            strike_repeats,
            unattended,
        } => {
            return tidy::run(
                &paths,
                &tidy::Asked {
                    soul,
                    apply,
                    sleep,
                    strike_repeats,
                    unattended,
                },
            );
        }
        Command::Embedding => {
            let fetched = download_model(&paths)?;
            clanka::ui::print(&format!(
                "The embedding model is {} in {}.",
                fetched.model, fetched.dir
            ));
            Ok(())
        }
        Command::Memories { soul } => memories(&paths, &soul),
        Command::Rpc => rpc::serve(paths),
        Command::Tics { replies, json } => tics(&replies, json),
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
            command: HermesCommand::Nightshade { profile, model },
        } => {
            status::phase(&format!("Setting up the {profile} profile"));
            hermes::nightshade(&profile, model.as_deref())
        }
        Command::Hermes {
            command: HermesCommand::Refresh { no_restart },
        } => hermes::refresh(!no_restart),
        Command::Hermes {
            command: HermesCommand::Restart,
        } => {
            status::phase("Restarting the gateway");
            let done = actions::hermes_restart(hermes::plugin_installed(), hermes::restart)?;
            status::quiet();
            clanka::ui::success(&format!("Restarted {}.", done.restarted.join(" and ")));
            Ok(())
        }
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

fn tics(replies: &[PathBuf], json: bool) -> Result<()> {
    let mut texts = Vec::new();
    if replies.is_empty() {
        texts.push(("-".to_owned(), std::io::read_to_string(std::io::stdin())?));
    }
    for path in replies {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        texts.push((path.display().to_string(), text));
    }
    let bodies: Vec<&str> = texts.iter().map(|(_, text)| text.as_str()).collect();
    let found: Vec<_> = texts
        .iter()
        .map(|(name, _)| name)
        .zip(actions::tics(&bodies))
        .collect();
    if json {
        let all: Vec<_> = found
            .iter()
            .map(|(name, reply)| {
                let tics: Vec<_> = reply
                    .tics
                    .iter()
                    .map(|t| {
                        serde_json::json!({"kind": actions::tic_name(t.kind), "quote": t.quote})
                    })
                    .collect();
                serde_json::json!({"reply": name, "tics": tics})
            })
            .collect();
        clanka::ui::print(&serde_json::to_string_pretty(&all)?);
        return Ok(());
    }
    for (name, reply) in &found {
        for t in &reply.tics {
            clanka::ui::print(&format!(
                "{name}: {}: \"{}\"",
                actions::tic_name(t.kind),
                t.quote
            ));
        }
    }
    let total: usize = found.iter().map(|(_, r)| r.tics.len()).sum();
    let with = found.iter().filter(|(_, r)| !r.tics.is_empty()).count();
    clanka::ui::print(&format!(
        "{total} tics in {with} of {} replies",
        found.len()
    ));
    Ok(())
}

fn memories(paths: &Paths, soul: &Path) -> Result<()> {
    use clanka_protocol::model::Status;
    let companion = setup::open(paths, soul, SharedEmbedder::load(paths)?, None)?;
    let overview = actions::overview(&companion, None)?;
    match &overview.mood {
        Some(m) => clanka::ui::print(&format!(
            "Mood: valence {:+.1}, energy {:+.1}, warmth {:+.1}. Why: {}",
            m.valence, m.energy, m.warmth, m.cause
        )),
        None => clanka::ui::print("Mood: not set yet."),
    }
    if let Some(note) = &overview.note {
        clanka::ui::print(&format!("Note for the next reply: {note}"));
    }
    for section in &overview.sections {
        clanka::ui::print(&format!(
            "\n{}:\n{}",
            section.name.as_str(),
            section
                .versions
                .last()
                .map(|v| v.content.as_str())
                .filter(|c| !c.trim().is_empty())
                .unwrap_or("(empty)")
        ));
    }
    let all: Vec<_> = actions::memories(&companion)?
        .into_iter()
        .filter(|m| m.status == Status::Active)
        .collect();
    let (threads, memories): (Vec<_>, Vec<_>) = all.iter().partition(|m| m.is_open_thread());
    clanka::ui::print(&format!("\nOpen threads ({}):", threads.len()));
    for m in threads {
        let urgency = m.urgency.map(|u| u.as_str()).unwrap_or("?");
        clanka::ui::print(&format!(
            "#{} [{urgency}, {}, {}] {}",
            m.id,
            m.level.as_str(),
            clanka_core::context::date(m.created_at),
            m.interpretation
        ));
    }
    clanka::ui::print(&format!("\nMemories ({}):", memories.len()));
    for m in memories {
        let valence = m.valence.map(|v| format!(", {v:+.1}")).unwrap_or_default();
        let facts = if m.facts.is_empty() {
            String::new()
        } else {
            format!(" facts {}", serde_json::Value::Object(m.facts.clone()))
        };
        let closed = if m.resolved_at.is_some() {
            ", closed"
        } else {
            ""
        };
        let dreamt = if m.dreamt { ", dreamt" } else { "" };
        clanka::ui::print(&format!(
            "#{} [{}{closed}{dreamt}, {}{valence}, {}] {}{facts}",
            m.id,
            m.kind.as_str(),
            m.level.as_str(),
            clanka_core::context::date(m.created_at),
            m.interpretation
        ));
    }
    Ok(())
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

    /// The commands the app runs, each as the `clanka rpc` method that does
    /// what it does.
    const IN_THE_APP: &[(&str, &str)] = &[
        ("list", "list"),
        ("memories", "memories"),
        ("recall", "recall"),
        ("doctor log", "doctor.log"),
        ("doctor check-facts", "doctor.check_facts"),
        ("doctor freeze", "doctor.freeze"),
        ("doctor unfreeze", "doctor.unfreeze"),
        ("doctor end-session", "doctor.end_session"),
        ("doctor rollback", "doctor.rollback"),
        ("doctor delete", "doctor.delete"),
        ("doctor reinterpret", "doctor.reinterpret"),
        ("doctor snapshot", "doctor.snapshot"),
        ("doctor snapshots", "doctor.snapshots"),
        ("doctor delete-snapshot", "doctor.snapshot_remove"),
        ("doctor restore", "doctor.restore"),
        ("hermes restart", "hermes.restart"),
        ("soul lint", "soul.lint"),
        ("soul guide", "soul.guide"),
        ("soul draft", "soul.draft"),
        ("soul persona", "soul.persona"),
        ("soul continue", "soul.continue"),
        ("soul update", "soul.update"),
        ("soul fork", "soul.fork"),
        ("lore new", "lore.new"),
        ("lore edit", "lore.set"),
        ("lore set", "lore.set"),
        ("lore list", "lore.list"),
        ("lore show", "lore.show"),
        ("lore lint", "lore.lint"),
        ("lore notes", "lore.notes"),
        ("lore forget", "lore.forget"),
        ("lore strike", "lore.strike"),
        ("lore redigest", "lore.redigest"),
        ("init", "init"),
        ("embedding", "embedding.download"),
        ("doctor reembed", "doctor.reembed"),
        ("import", "import"),
        ("export", "export"),
        ("tidy", "tidy"),
        ("tics", "tics"),
        ("eval", "eval"),
    ];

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
    const LATER: &[(&str, u8)] = &[
        ("upgrade", 4),
        ("hermes profile", 5),
        ("hermes nightshade", 5),
        ("hermes refresh", 5),
    ];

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
            "clanka init help",
            "clanka chat help",
            "clanka doctor delete-all help",
            "clanka doctor log help",
            "clanka doctor rollback help",
            "clanka list help",
            "clanka export help",
            "clanka import help",
            "clanka recall help",
            "clanka eval help",
            "clanka embedding help",
            "clanka rpc help",
            "clanka upgrade help",
            "clanka diagnostics help",
            "clanka soul help",
            "clanka help soul help",
        ] {
            let err = parse(line).expect_err(line);
            assert_eq!(err.kind(), ErrorKind::DisplayHelp, "{line}");
        }
        assert!(parse("clanka init Nova").is_ok());
        assert!(parse("clanka init Nova --from -").is_ok());
        assert!(parse("clanka soul lint --json --strict x.md").is_ok());
        assert!(parse("clanka soul draft Mara --brief dry").is_ok());
        assert!(parse("clanka doctor log x.md --since 6h").is_ok());
        assert!(parse("clanka doctor rollback x.md --to 2026-03-09T14:30:05").is_ok());
        assert!(parse("clanka doctor delete x.md 12 15").is_ok());
        assert!(parse("clanka doctor restore x.md 1796420000000-manual.db").is_ok());
        assert!(parse("clanka export x.md out").is_ok());
        assert!(parse("clanka recall x.md concert").is_ok());
        assert!(parse("clanka diagnostics --since 2d --json").is_ok());
        assert!(parse("clanka diagnostics send").is_ok());
        assert!(parse("clanka diagnostics token --clear").is_ok());
        assert!(parse("clanka diagnostics token --new").is_ok());
        assert!(parse("clanka diagnostics token --new --clear").is_err());
        let err = parse("clanka diagnostics send help").expect_err("send help");
        assert_eq!(err.kind(), ErrorKind::DisplayHelp);
    }
}
