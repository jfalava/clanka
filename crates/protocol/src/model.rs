//! What the methods answer with: a companion's memory as `clanka rpc` sends
//! it. The shapes are the core's own (`clanka-core`), which `clanka rpc`
//! converts through JSON; a test in the CLI fails when the two drift apart.
//! Times are milliseconds since the epoch.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

macro_rules! words {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $text)] $variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The word the core stores and sends.
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }
        }
    };
}

words! {
    /// How deeply a memory is burned in, weakest first.
    Level { Faint = "faint", Normal = "normal", Vivid = "vivid", Seared = "seared" }
}

words! {
    MemoryType {
        UserFact = "user_fact",
        Preference = "preference",
        Episode = "episode",
        Relationship = "relationship",
        Promise = "promise",
        Opinion = "opinion",
        OpenThread = "open_thread",
        PersonaNote = "persona_note",
    }
}

words! {
    /// How urgently an open thread wants resolving.
    Urgency { Simmering = "simmering", Hot = "hot" }
}

words! {
    /// Whether a memory is current or another replaced it.
    Status { Active = "active", Superseded = "superseded" }
}

words! {
    Speaker { User = "user", Companion = "companion" }
}

words! {
    /// The soul.md sections a companion writes itself.
    Section { AboutUser = "about_user", Relationship = "relationship" }
}

words! {
    /// What is open: a dream, a conversation, or neither.
    Session { Dream = "dream", Conversation = "conversation", None = "none" }
}

/// One soul.md on the machine, read without opening its database.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    /// The soul.md's path, which every CLI command takes.
    pub soul: String,
    /// `None` when the soul.md does not load; `error` says why.
    pub id: Option<Uuid>,
    pub name: Option<String>,
    /// The size of its database, or `None` when it was never opened.
    pub db_bytes: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mood {
    pub valence: f64,
    pub energy: f64,
    pub warmth: f64,
    pub cause: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionVersion {
    pub id: i64,
    pub content: String,
    pub persona_hash: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionHistory {
    pub name: Section,
    /// Every version, oldest first; the last one is current.
    pub versions: Vec<SectionVersion>,
}

/// A companion at a glance: its state and what it keeps besides memories.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overview {
    pub id: Uuid,
    pub name: String,
    pub soul: String,
    pub frozen: bool,
    /// Out of character in a Hermes chat (`/ooc`): memory is frozen until
    /// the user leaves it there, or the doctor unfreezes it.
    pub ooc: bool,
    pub archived: bool,
    /// Whether the soul.md no longer holds the persona its memories were written under.
    pub persona_changed: bool,
    pub session: Session,
    /// Nights that ended and still wait to be slept on.
    pub nights_waiting: usize,
    pub mood: Option<Mood>,
    /// The note the companion left itself for its next reply.
    pub note: Option<String>,
    pub sections: Vec<SectionHistory>,
    /// The model that re-reads its memories, or `None` without a `[model]` for it.
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    pub id: i64,
    pub kind: MemoryType,
    pub level: Level,
    pub facts: Map<String, Value>,
    pub interpretation: String,
    pub status: Status,
    pub superseded_by: Option<i64>,
    pub occurred_at: Option<i64>,
    pub persona_hash: String,
    pub strength: Option<f64>,
    pub urgency: Option<Urgency>,
    pub resolved_at: Option<i64>,
    pub valence: Option<f64>,
    pub dreamt: bool,
    pub recall_count: i64,
    pub last_recalled_session: Option<i64>,
    pub source_turns: Vec<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Memory {
    /// An open thread that was not closed.
    pub fn is_open_thread(&self) -> bool {
        self.kind == MemoryType::OpenThread && self.resolved_at.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryVersion {
    pub id: i64,
    pub interpretation: String,
    pub level: Level,
    pub persona_hash: String,
    pub reason: String,
    pub drift_magnitude: Option<f64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceTurn {
    pub id: i64,
    pub session: i64,
    pub speaker: Speaker,
    pub content: String,
    pub echo: bool,
    pub created_at: i64,
    /// Taken out of the conversation by a rewind out of character.
    pub hidden: bool,
}

/// One memory's history and the turns it was written from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detail {
    /// Oldest first; the last one is current.
    pub versions: Vec<MemoryVersion>,
    pub turns: Vec<SourceTurn>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recalled {
    pub memory: Memory,
    pub relevance: f64,
    pub score: f64,
}

/// What a query brings up, best first, and the limits it was found under.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Found {
    pub found: Vec<Recalled>,
    pub limit: usize,
    pub min_relevance: f64,
    pub min_score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteEntry {
    pub id: i64,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub target_id: Option<i64>,
    pub payload: Value,
    pub created_at: i64,
}

/// A memory with a fact never said in the turns it cites, or, with `fact`
/// `None`, one with facts and no turns to check them against.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactIssue {
    pub memory: i64,
    pub fact: Option<(String, String)>,
}

/// What deleting memories removes besides them, or removed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deletion {
    /// Turns no other memory cites, which leave the transcript.
    pub turns: Vec<i64>,
    /// Memories they had replaced, current again.
    pub restored: Vec<i64>,
    /// The snapshots, by name, that still hold one of them: a delete leaves
    /// those as they are.
    pub snapshots: Vec<String>,
}

words! {
    /// Why a snapshot was taken: by hand (kept until deleted), by tidy before
    /// a rebuild or a sleep, by a restore of what it replaced, or an export's
    /// database kept when the export was deleted.
    SnapshotReason {
        Manual = "manual",
        Tidy = "tidy",
        Restore = "restore",
        Export = "export",
    }
}

/// A copy of a companion's whole database, to go back to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    /// Its name, which `doctor.restore` and `doctor.snapshot_remove` take.
    pub name: String,
    pub taken_at: i64,
    pub reason: SnapshotReason,
    pub bytes: u64,
}

/// What restoring a snapshot would undo: what was written since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestorePlan {
    pub snapshot: Snapshot,
    pub memories: usize,
    pub turns: usize,
    /// Every write since, edits, deletes and repairs included.
    pub writes: usize,
}

/// A snapshot restored, and the one taken first of what it replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Restored {
    pub from: Snapshot,
    pub kept: Snapshot,
}

/// What a rollback undoes, or undid.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rollback {
    pub removed: Vec<i64>,
    pub restored: Vec<i64>,
    pub reopened: Vec<i64>,
    pub kept_seared: Vec<i64>,
    pub state_rows: usize,
}

/// What a rollback would do, and the newest write-log entry it was worked out
/// against, which the rollback itself sends back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RollbackPlan {
    pub plan: Rollback,
    pub seen: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frozen {
    pub frozen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ended {
    /// What was open and no longer is.
    pub ended: Session,
}

/// How re-reading memories went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reread {
    pub rewritten: usize,
    pub model_calls: usize,
    /// Calls of the model that were refused, each as `name: why`.
    pub refused: Vec<String>,
}

/// What `clanka soul lint` says about a soul. `soul lint --json` prints it as
/// it is, so its fields keep their order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lint {
    /// False when the text does not even parse as a soul.md; then `warnings`
    /// holds the parse error and the counts are zero.
    pub valid: bool,
    pub core_values: usize,
    /// Estimated tokens the persona adds to every chat turn.
    pub chat_tokens: usize,
    /// Estimated tokens of the memory writer's system prompt: persona,
    /// instructions and actions.
    pub memory_tokens: usize,
    pub warnings: Vec<String>,
    /// Guesses that need no action: a turn of phrase seen once.
    pub notes: Vec<String>,
}

/// A file as it is on disk, to edit: its whole text and the SHA-256 (hex) a
/// write sends back, so an edit made elsewhere meanwhile is not overwritten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileText {
    pub path: String,
    pub text: String,
    pub hash: String,
}

/// A soul.md written: its new hash and what the lint says of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoulWritten {
    pub hash: String,
    pub lint: Lint,
}

/// Whether a persona choice changed anything: false when the persona had not
/// changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settled {
    pub changed: bool,
}

/// How `soul update` went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Updated {
    /// False when there was nothing to update.
    pub changed: bool,
    pub rewritten: usize,
    pub model_calls: usize,
    /// Still frozen, because it was before the update.
    pub frozen: bool,
}

/// A fork: the companion archived and the one its soul.md now starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Forked {
    pub archived: Uuid,
    pub id: Uuid,
}

/// A companion a model drafted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drafted {
    pub soul: String,
    pub id: Uuid,
    /// How many times the model wrote the body.
    pub rounds: usize,
    pub lint: Lint,
}

/// A companion `init` made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Created {
    pub soul: String,
    pub id: Uuid,
}

/// A companion written to an export directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exported {
    pub dir: String,
    pub name: String,
    pub id: Uuid,
    /// Its lore grants: the lore is not in the export.
    pub lore: Vec<String>,
    /// Where this machine's lore is, to copy along.
    pub lore_dir: String,
}

/// A companion set up from an export directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Imported {
    pub soul: String,
    pub name: String,
    pub id: Uuid,
    pub check: Check,
    /// Its lore grants that name no entry here, as sentences.
    pub missing_lore: Vec<String>,
    /// Where this machine's lore is, to copy the missing entries into.
    pub lore_dir: String,
}

/// Whether an imported companion was opened to check it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// It opened: the key fits and the copy is whole.
    Opened,
    /// It was not opened, e.g. the embedding model is not here.
    Unchecked { why: String },
    /// Its vectors come from another embedding model: rebuild them first.
    Reembed { stored: String },
}

/// What `export.remove` left in the directory, which then stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportRemoved {
    pub left: Vec<String>,
    /// The snapshot the export's database was kept as, when the companion is
    /// set up on this machine and its key opens it.
    pub kept: Option<Snapshot>,
}

/// What `clanka tidy` found and did, section by section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TidyReport {
    pub sections: Vec<TidySection>,
    /// The chores still left for the owner.
    pub left: usize,
    /// Cancelled after some chore ran: the sections are what it got to.
    pub stopped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TidySection {
    pub head: TidyHead,
    pub chores: Vec<Chore>,
}

/// What a section of the report is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TidyHead {
    Companion {
        id: Uuid,
        name: String,
        soul: String,
    },
    /// A soul.md that does not load.
    Unloaded { soul: String },
    /// The world's lore.
    Lore { dir: String },
}

/// One thing tidy found or did. Sizes are bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "chore", rename_all = "snake_case", deny_unknown_fields)]
pub enum Chore {
    DoesNotLoad {
        error: String,
    },
    SoulLint {
        warning: String,
    },
    /// A lore grant that names no entry here.
    MissingGrant {
        grant: String,
    },
    NeverOpened,
    /// A snapshot taken before a rebuild or a sleep, to go back to.
    Snapshot {
        name: String,
    },
    /// Its vectors are from another embedding model.
    StaleVectors,
    Rebuilt {
        memories: usize,
    },
    /// A step that did not run: `error` is `None` when another process was
    /// writing to the database.
    Skipped {
        step: TidyStep,
        error: Option<String>,
    },
    DoesNotOpen {
        error: String,
    },
    PersonaChanged,
    Frozen,
    /// Facts never said in the turns they cite.
    UnsaidFacts {
        facts: usize,
    },
    OpenConversation {
        days: i64,
    },
    /// Nights ended but never slept on.
    Unslept {
        nights: usize,
    },
    /// Nights to sleep on, with no `[model]` to sleep with.
    NoModelToSleep {
        nights: usize,
    },
    Slept {
        nights: usize,
    },
    SleepFailed {
        error: String,
    },
    QueuedLore {
        lines: usize,
    },
    Flushed {
        lines: usize,
    },
    FlushFailed {
        lines: usize,
        error: String,
    },
    Size {
        bytes: u64,
    },
    FreeSpace {
        bytes: u64,
    },
    Compacted {
        before: u64,
        after: u64,
    },
    LoreLint {
        problem: String,
    },
    /// A ledger line that repeats an earlier one by the same writer.
    Repeated {
        entry: String,
        name: String,
        line: String,
        earlier: String,
    },
    StruckRepeats {
        lines: usize,
    },
    /// An entry a companion started and nobody wrote.
    Stub {
        entry: String,
    },
    DigestDue {
        entry: String,
        lines: usize,
    },
    /// Lines by a writer not on this machine.
    Strangers {
        entry: String,
        name: String,
        lines: usize,
    },
}

words! {
    /// A tidy step that can be skipped.
    TidyStep {
        Snapshotting = "snapshotting",
        Rebuilding = "rebuilding",
        Opening = "opening",
        Compacting = "compacting",
    }
}

words! {
    /// Whether a chore still needs the owner, was done, or only says something.
    ChoreState {
        Left = "left",
        Done = "done",
        Note = "note",
    }
}

impl Chore {
    pub fn state(&self) -> ChoreState {
        match self {
            Chore::MissingGrant { .. }
            | Chore::NeverOpened
            | Chore::Snapshot { .. }
            | Chore::Size { .. }
            | Chore::Strangers { .. } => ChoreState::Note,
            Chore::Rebuilt { .. }
            | Chore::Slept { .. }
            | Chore::Flushed { .. }
            | Chore::Compacted { .. }
            | Chore::StruckRepeats { .. } => ChoreState::Done,
            Chore::DoesNotLoad { .. }
            | Chore::SoulLint { .. }
            | Chore::StaleVectors
            | Chore::Skipped { .. }
            | Chore::DoesNotOpen { .. }
            | Chore::PersonaChanged
            | Chore::Frozen
            | Chore::UnsaidFacts { .. }
            | Chore::OpenConversation { .. }
            | Chore::Unslept { .. }
            | Chore::NoModelToSleep { .. }
            | Chore::SleepFailed { .. }
            | Chore::QueuedLore { .. }
            | Chore::FlushFailed { .. }
            | Chore::FreeSpace { .. }
            | Chore::LoreLint { .. }
            | Chore::Repeated { .. }
            | Chore::Stub { .. }
            | Chore::DigestDue { .. } => ChoreState::Left,
        }
    }
}

/// What `clanka eval` found over a cases file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvalReport {
    pub cases: Vec<EvalCase>,
    /// The expected texts that came up, and how many were expected in all.
    pub found: usize,
    pub expected: usize,
    /// The mean of 1/rank over every expected text, a miss counting 0.
    pub mean_rank: f64,
    /// The rejected texts that came up.
    pub unwanted: usize,
}

impl EvalReport {
    /// Whether every expected text came up and no rejected one did, as
    /// `clanka eval`'s exit status says.
    pub fn passed(&self) -> bool {
        self.found == self.expected && self.unwanted == 0
    }
}

/// One case: its query, how many memories it recalled, and each text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvalCase {
    pub query: String,
    pub recalled: usize,
    /// Each expected text, at its 1-based rank, or `None` when it was missed.
    pub expected: Vec<EvalText>,
    /// The rejected texts that came up, each at its rank.
    pub unwanted: Vec<EvalText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvalText {
    pub text: String,
    pub rank: Option<usize>,
}

/// The prose tics in one reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyTics {
    pub tics: Vec<Tic>,
}

/// A shape of sentence a model repeats, and the words that carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tic {
    pub kind: TicKind,
    pub quote: String,
}

words! {
    /// Which tic: `clanka tics` names each in words.
    TicKind {
        Negation = "negation",
        Label = "label",
        Fragments = "fragments",
        Maxim = "maxim",
    }
}

/// The embedding model config.toml names, and whether it is here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelState {
    /// `[embedding] model`: `english`, `multilingual` or `nomic`.
    pub setting: String,
    /// The model's ID, as stored with the vectors it makes.
    pub model: String,
    pub dir: String,
    /// Its files not in `dir`, by name. Only whether they exist is checked.
    pub missing: Vec<String>,
}

/// What `embedding.download` fetched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelFetched {
    pub model: String,
    pub dir: String,
    /// The files fetched, by name; none when every one was already whole.
    pub fetched: Vec<String>,
}

/// A companion's vectors, rebuilt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reembedded {
    /// The model that made them.
    pub model: String,
    pub memories: usize,
    /// Whether they came from another model before: a process still open on
    /// that one, such as a Hermes gateway, fails its turns until restarted.
    pub changed: bool,
}

/// What `hermes.restart` restarted: systemd units by name, or `hermes gateway`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayRestarted {
    pub restarted: Vec<String>,
}

words! {
    /// What a lore ledger line is.
    LineKind {
        Deed = "deed",
        Note = "note",
        Digest = "digest",
        Strike = "strike",
        Retract = "retract",
        Stub = "stub",
    }
}

words! {
    /// How a ledger line's writer knows it, strongest first.
    Provenance {
        Narrated = "narrated",
        Told = "told",
        Claimed = "claimed",
        WorkedOut = "worked_out",
        Dreamt = "dreamt",
    }
}

/// One entry of `clanka lore list`, or the error that keeps it from being read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreListed {
    pub id: String,
    pub title: Option<String>,
    /// Lines standing since the last digest.
    pub standing: usize,
    pub stub: bool,
    pub sealed: bool,
    pub error: Option<String>,
}

/// The world's lore on a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreIndex {
    pub dir: String,
    pub entries: Vec<LoreListed>,
    /// Files in the directory whose name is no entry ID, so are not read.
    pub unread: Vec<String>,
}

/// A line a companion added to an entry's ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreLine {
    pub id: Uuid,
    /// The ID as `clanka lore show` prints it and `lore.strike` takes it.
    pub short: String,
    pub kind: LineKind,
    /// The writer's companion ID, or `user`.
    pub by: String,
    pub name: String,
    pub provenance: Option<Provenance>,
    pub at: i64,
    pub text: String,
}

/// A deed that makes a sentence of the entry's text untrue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchored {
    pub line: LoreLine,
    pub quote: String,
}

/// One entry and what stands in its ledger (`clanka lore show`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreEntry {
    pub id: String,
    pub title: String,
    /// The user's text, without the frontmatter. Empty for a stub.
    pub text: String,
    pub stub: bool,
    pub sealed: bool,
    pub digest: Option<LoreLine>,
    pub anchored: Vec<Anchored>,
    /// Lines after the digest, strongest first, newest first within each.
    pub lines: Vec<LoreLine>,
    pub struck: usize,
    pub unreadable: usize,
    /// The entry's file to edit. For a stub nobody has written, the text
    /// `lore new` would write and the hash of an empty file, so a save after
    /// someone created it is refused as stale.
    pub file: FileText,
}

/// An entry started with `lore.new`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreCreated {
    pub path: String,
    /// Whether git keeps the lore's changes on record.
    pub git: bool,
}

/// An entry's file written whole: its new hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreWritten {
    pub hash: String,
}

/// What `clanka lore lint` finds. An error keeps companions from reading the lore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreLint {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub entries: usize,
}

/// The line a strike hid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Struck {
    pub line: LoreLine,
}

/// How many lines a strike by companion hid, or would hide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StruckBy {
    pub struck: usize,
}

/// A companion's note on the lore, private or released.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreNote {
    pub id: i64,
    pub entry: String,
    pub text: String,
    pub provenance: Provenance,
    /// The ledger line it was released as, as `lore.strike` takes it.
    pub released: Option<String>,
    pub created_at: i64,
}

/// Whether `lore.redigest` wrote a digest: not when the entry has no lines to
/// fold, is sealed, or the digest was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redigested {
    pub digest: bool,
}
