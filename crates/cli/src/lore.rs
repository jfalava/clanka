//! `clanka lore`: writing the world's lore and keeping what companions add to
//! it in check (see [`clanka_core::lore`]).

use crate::actions;
use anyhow::{Context, Result, bail};
use clanka::setup::{self, Config, Paths, SharedEmbedder};
use clanka_core::Lore;
use clanka_core::lore::parse_entry;
use clanka_core::soul::Soul;
use clanka_protocol::model::{LineKind, LoreEntry, LoreIndex, LoreLine, Provenance};
use clap::Subcommand;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum LoreCommand {
    /// Start an entry: a file with its frontmatter, to fill in with `edit`.
    ///
    /// The ID is the entry's path under the lore directory without `.md`: segments of a-z,
    /// 0-9 and -, separated by /, such as `moonrot` or `ashford/manor`. Makes the directory
    /// a git repository when git is installed and it isn't one yet, so every change to the
    /// lore is on record.
    #[command(
        after_long_help = "Example:\n  clanka lore new ashford/manor --title \"Ashford Manor\""
    )]
    New {
        id: String,
        /// The entry's title; the ID's last segment unless given.
        #[arg(long)]
        title: Option<String>,
    },
    /// Edit an entry in $EDITOR; it is written back only when its frontmatter parses.
    #[command(after_long_help = "Example:\n  clanka lore edit moonrot")]
    Edit { id: String },
    /// Replace an entry's whole file with another, or standard input with `-`.
    #[command(
        after_long_help = "Example:\n  clanka lore set moonrot --file moonrot.md\n  \
        pbpaste | clanka lore set moonrot --file -"
    )]
    Set {
        id: String,
        #[arg(long, value_name = "FILE")]
        file: PathBuf,
    },
    /// List every entry: its title, and how many lines companions added.
    #[command(after_long_help = "Example:\n  clanka lore list")]
    List,
    /// Print an entry and every line standing in its ledger, with their IDs.
    #[command(after_long_help = "Example:\n  clanka lore show moonrot")]
    Show { id: String },
    /// Check every entry, every ledger and every soul's grants.
    ///
    /// An entry that doesn't parse, a file whose name is no entry ID, a title or alias
    /// several entries go by and an unreadable ledger line are errors; a grant or an
    /// `opens` that names no entry is a warning. Exits non-zero on an error.
    #[command(after_long_help = "Example:\n  clanka lore lint")]
    Lint,
    /// List a companion's notes on the lore, private and released, newest first.
    #[command(
        after_long_help = "Example:\n  clanka lore notes ~/.config/clanka/souls/<id>.md moonrot"
    )]
    Notes {
        #[arg(help = crate::SOUL_HELP)]
        soul: PathBuf,
        /// Only the notes on this entry.
        id: Option<String>,
    },
    /// Delete one of a companion's notes, the only way a note goes.
    ///
    /// A note it released stays in the entry's ledger; strike that line too.
    #[command(after_long_help = "Example:\n  clanka lore forget ~/.config/clanka/souls/<id>.md 12")]
    Forget {
        #[arg(help = crate::SOUL_HELP)]
        soul: PathBuf,
        /// The note's number, as `clanka lore notes` prints it.
        note: i64,
    },
    /// Hide a companion's line from every reader: one line, or everything one companion
    /// added since a time.
    ///
    /// The line stays in the ledger, with your strike after it.
    #[command(after_long_help = "Example:\n  \
        clanka lore strike moonrot 3fa9c2d1\n  \
        clanka lore strike --by ~/.config/clanka/souls/<id>.md --since 2d")]
    Strike {
        /// The entry, then the line's ID as `clanka lore show` prints it.
        #[arg(num_args = 0..=2, value_names = ["ID", "LINE"])]
        line: Vec<String>,
        /// Strike every line this companion added, in every entry.
        #[arg(long, value_name = "SOUL", requires = "since", conflicts_with = "line")]
        by: Option<PathBuf>,
        /// With --by: from then on (45m, 6h, 2d ago, or a UTC time).
        #[arg(long, value_name = "WHEN")]
        since: Option<String>,
    },
    /// Fold an entry's lines into a new digest now, on a companion's model.
    ///
    /// The keeper does this on its own after a night once an entry has more than 20 lines
    /// since its last digest. The digest is written in no companion's voice and checked
    /// like the keeper's: every name and number in it must be in the entry or a line it cites.
    #[command(
        after_long_help = "Example:\n  clanka lore redigest ~/.config/clanka/souls/<id>.md moonrot"
    )]
    Redigest {
        #[arg(help = crate::SOUL_HELP)]
        soul: PathBuf,
        id: String,
    },
}

impl LoreCommand {
    pub fn name(&self) -> &'static str {
        match self {
            Self::New { .. } => "lore new",
            Self::Edit { .. } => "lore edit",
            Self::Set { .. } => "lore set",
            Self::List => "lore list",
            Self::Show { .. } => "lore show",
            Self::Lint => "lore lint",
            Self::Notes { .. } => "lore notes",
            Self::Forget { .. } => "lore forget",
            Self::Strike { .. } => "lore strike",
            Self::Redigest { .. } => "lore redigest",
        }
    }
}

/// Returns false when `lint` found an error.
pub fn run(paths: &Paths, command: LoreCommand) -> Result<bool> {
    let config = Config::load(paths)?;
    let lore = config.lore(paths);
    match command {
        LoreCommand::New { id, title } => {
            if lore.entry_path(&id).exists() {
                bail!(
                    "{} exists already; edit it with `clanka lore edit {id}`",
                    lore.entry_path(&id).display()
                );
            }
            let created = actions::lore_new(&lore, &id, title)?;
            clanka::ui::print(&format!("Write the entry: {}", created.path));
            clanka::ui::print(&format!(
                "Then grant it in a soul.md's frontmatter: lore = [\"{id}\"]"
            ));
            if !created.git {
                clanka::ui::print(
                    "git is not installed, so changes to the lore are not kept on record.",
                );
            }
        }
        LoreCommand::Edit { id } => edit(&lore, &id)?,
        LoreCommand::Set { id, file } => {
            let text = if file == Path::new("-") {
                let mut text = String::new();
                std::io::stdin().read_to_string(&mut text)?;
                text
            } else {
                std::fs::read_to_string(&file)
                    .with_context(|| format!("reading {}", file.display()))?
            };
            actions::lore_set(&lore, &id, &text, None)?;
            clanka::ui::print(&format!("Wrote {}.", lore.entry_path(&id).display()));
        }
        LoreCommand::List => list(&actions::lore_list(&lore)?),
        LoreCommand::Show { id } => show(&actions::lore_show(&lore, &id)?),
        LoreCommand::Lint => {
            let found = actions::lore_lint(paths, &lore)?;
            for e in &found.errors {
                clanka::ui::print(&format!("error: {e}"));
            }
            for w in &found.warnings {
                clanka::ui::print(&format!("warning: {w}"));
            }
            if found.errors.is_empty() && found.warnings.is_empty() {
                clanka::ui::print(&format!("{} entries, all well.", found.entries));
            }
            return Ok(found.errors.is_empty());
        }
        LoreCommand::Notes { soul, id } => {
            let companion = setup::open(paths, &soul, SharedEmbedder::load(paths)?, None)?;
            let notes = actions::lore_notes(&companion, id.as_deref())?;
            if notes.is_empty() {
                clanka::ui::print(&format!(
                    "{} keeps no notes on that.",
                    companion.soul().traits.name
                ));
            }
            for note in notes {
                let released = match &note.released {
                    Some(line) => format!(", released as [{}]", short(line)),
                    None => String::new(),
                };
                clanka::ui::print(&format!(
                    "{:>4}  {}  {} ({}{released})",
                    note.id,
                    note.entry,
                    note.text,
                    note.provenance.as_str()
                ));
            }
        }
        LoreCommand::Forget { soul, note } => {
            let mut companion = setup::open(paths, &soul, SharedEmbedder::load(paths)?, None)?;
            let gone = actions::lore_forget(&mut companion, note)?;
            clanka::ui::print(&format!(
                "Forgot note {note} on {}: {}",
                gone.entry, gone.text
            ));
            if let Some(line) = gone.released {
                clanka::ui::print(&format!(
                    "It was released; strike it from the ledger too: clanka lore strike {} {}",
                    gone.entry,
                    short(&line)
                ));
            }
        }
        LoreCommand::Strike { line, by, since } => match (by, &line[..]) {
            (Some(soul), _) => {
                let soul = Soul::load(&soul)?;
                let from = crate::doctor::when(since.as_deref().unwrap_or_default(), now())?;
                let struck = actions::lore_strike_by(&lore, &soul, from, now(), false)?.struck;
                clanka::ui::print(&format!(
                    "Struck {struck} lines {} added.",
                    soul.traits.name
                ));
            }
            (None, [id, reference]) => {
                let struck = actions::lore_strike(&lore, id, reference, now())?.line;
                clanka::ui::print(&format!(
                    "Struck [{}] from {id}: {}",
                    struck.short, struck.text
                ));
            }
            _ => bail!("give the entry and the line (clanka lore strike <id> <line>), or --by"),
        },
        LoreCommand::Redigest { soul, id } => {
            let Some(model) = &config.model_of(&soul)? else {
                bail!(
                    "no companion model configured to write the digest; add a [model] section to {}",
                    paths.config_file().display()
                );
            };
            let mut companion =
                setup::open(paths, &soul, SharedEmbedder::load(paths)?, Some(model))?;
            if actions::lore_redigest(&mut companion, &id)?.digest {
                clanka::ui::print(&format!("{id} has a new digest."));
            } else {
                clanka::ui::print(&format!(
                    "No digest: {id} has no lines to fold, is sealed, or the digest was refused."
                ));
            }
        }
    }
    Ok(true)
}

/// A released note's line as `clanka lore strike` takes it.
fn short(line: &str) -> &str {
    &line[line.len().saturating_sub(8)..]
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn edit(lore: &Lore, id: &str) -> Result<()> {
    let path = lore.entry_path(id);
    let text = std::fs::read_to_string(&path).with_context(|| {
        format!(
            "reading {}; start it with `clanka lore new {id}`",
            path.display()
        )
    })?;
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| if cfg!(windows) { "notepad" } else { "vi" }.into());
    let scratch = std::env::temp_dir().join(format!(
        "clanka-lore-{}-{}.md",
        id.replace('/', "-"),
        std::process::id()
    ));
    std::fs::write(&scratch, &text)?;
    // sh gets the file as $1, so nothing in its path is read as shell; cmd
    // has no arguments of its own, so the path is quoted into the line.
    let status = if cfg!(windows) {
        crate::soul::shell(&format!("{editor} \"{}\"", scratch.display())).status()
    } else {
        crate::soul::shell(&format!("{editor} \"$1\""))
            .arg("sh")
            .arg(&scratch)
            .status()
    }
    .with_context(|| format!("running {editor}"))?;
    let edited = std::fs::read_to_string(&scratch)?;
    if !status.success() {
        let _ = std::fs::remove_file(&scratch);
        bail!("{editor} failed; {} is unchanged", path.display());
    }
    if let Err(e) = parse_entry(&edited) {
        bail!(
            "{e}; {} is unchanged and your edit is in {}",
            path.display(),
            scratch.display()
        );
    }
    let _ = std::fs::remove_file(&scratch);
    if edited == text {
        clanka::ui::print("No change.");
        return Ok(());
    }
    actions::lore_set(lore, id, &edited, None)?;
    clanka::ui::print(&format!("Wrote {}.", path.display()));
    Ok(())
}

fn list(index: &LoreIndex) {
    if index.entries.is_empty() && index.unread.is_empty() {
        clanka::ui::print(&format!(
            "No lore in {}. Start an entry with `clanka lore new <id>`.",
            index.dir
        ));
    }
    for entry in &index.entries {
        match (&entry.title, &entry.error) {
            (_, Some(e)) => clanka::ui::print(&format!("{}: {e}", entry.id)),
            (title, None) => {
                let stub = if entry.stub { ", a stub" } else { "" };
                let sealed = if entry.sealed { ", sealed" } else { "" };
                clanka::ui::print(&format!(
                    "{}: {} ({} lines standing{stub}{sealed})",
                    entry.id,
                    title.as_deref().unwrap_or_default(),
                    entry.standing
                ));
            }
        }
    }
    for path in &index.unread {
        clanka::ui::print(&format!(
            "{path}: not read: the name is no entry ID (segments of a-z, 0-9 and -)"
        ));
    }
}

fn label(line: &LoreLine) -> &'static str {
    line.provenance.map_or("", Provenance::as_str)
}

fn show(entry: &LoreEntry) {
    let id = &entry.id;
    clanka::ui::print(&format!("# {} ({id})", entry.title));
    if entry.stub {
        clanka::ui::print(&format!(
            "A stub: nobody has written it yet. `clanka lore new {id}` starts it."
        ));
    } else {
        clanka::ui::print(&entry.text);
    }
    for anchored in &entry.anchored {
        clanka::ui::print(&format!(
            "\nNo longer so: \"{}\" [{}] {}",
            anchored.quote, anchored.line.short, anchored.line.text
        ));
    }
    if let Some(digest) = &entry.digest {
        clanka::ui::print(&format!(
            "\nDigest [{}] ({}): {}",
            digest.short,
            label(digest),
            digest.text
        ));
    }
    if !entry.lines.is_empty() {
        clanka::ui::print("\nLines:");
    }
    for line in &entry.lines {
        clanka::ui::print(&format!(
            "[{}] {} by {} ({}): {}",
            line.short,
            kind_name(line.kind),
            line.name,
            label(line),
            line.text
        ));
    }
    if entry.struck > 0 || entry.unreadable > 0 {
        clanka::ui::print(&format!(
            "\n{} struck, {} unreadable ledger lines.",
            entry.struck, entry.unreadable
        ));
    }
}

/// The kind as `{:?}` printed the core's: `Deed`, `Note`.
fn kind_name(kind: LineKind) -> String {
    let word = kind.as_str();
    word[..1].to_uppercase() + &word[1..]
}

/// A soul's grants that name no entry here: a warning, since the entry may be
/// on another machine.
pub fn missing_grants(soul: &Soul, ids: &[String]) -> Vec<String> {
    unmatched_grants(soul, ids)
        .iter()
        .map(|g| missing_grant(g))
        .collect()
}

/// A soul's grants that name no entry here.
pub fn unmatched_grants(soul: &Soul, ids: &[String]) -> Vec<String> {
    soul.traits
        .lore
        .iter()
        .filter(|g| !ids.iter().any(|id| clanka_core::lore::grants(g, id)))
        .cloned()
        .collect()
}

/// The warning for a grant that names no entry here.
pub fn missing_grant(grant: &str) -> String {
    format!("lore grants {grant:?}, which names no entry here")
}
