//! What the app holds: the machines and their connections, the companion
//! being looked at and what has been read of it, and the repair at work.
//! Requests go out and answers come back in `actions.rs`.

use crate::editor::Target;
use crate::rpc::Client;
use clanka_protocol::model::{
    Chore, Deletion, Detail, EvalReport, ExportRemoved, FactIssue, Found, GatewayRestarted,
    Imported, Level, Lint, Listed, LoreEntry, LoreIndex, LoreLine, LoreLint, LoreNote, Memory,
    MemoryType, ModelState, Overview, ReplyTics, RestorePlan, RollbackPlan, Section, Snapshot,
    Status, StruckBy, TidyHead, TidyReport, TidyStep, WriteEntry,
};
use clanka_protocol::{Greeting, Progress};
use rune::{TextEdit, Waker};
use rune_kit::{PaneState, TableState};
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use uuid::Uuid;

/// The most memories one `doctor.reinterpret` takes (the core's `REINTERPRET_BATCH`).
pub const REREAD_BATCH: usize = 20;

/// A companion on a machine: the doctor switch and every answer are keyed by both.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CompanionKey {
    pub machine: String,
    pub companion: Uuid,
}

/// What a request's answer is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Purpose {
    Hello,
    List,
    Overview(Uuid),
    Memories(Uuid),
    Facts(Uuid),
    Detail(Uuid, i64),
    Recall(Uuid),
    Log(Uuid),
    DeletePlan(Uuid),
    RollbackPlan(Uuid),
    /// The Doctor tab's snapshots, and what restoring one would undo.
    Snapshots(Uuid),
    RestorePlan(Uuid),
    Repair(Uuid, RepairKind),
    Lint(Uuid),
    Persona(Uuid),
    Guide,
    /// A soul.md or a lore entry read to edit, and an edit of it written back.
    EditRead(Target),
    EditWrite(Target),
    /// The Lore page's reads, for the machine that answers.
    LoreList,
    LoreLint,
    LoreEntry(String),
    /// A change made from the Lore page.
    LoreChange(LoreChange),
    /// The companion's Lore tab: its notes, and what a strike by it would hide.
    Notes(Uuid),
    StrikePlan(Uuid),
    /// `soul.draft`: a new companion written by the machine's model.
    Draft,
    /// `embedding.state` for the machine that answers.
    ModelState,
    /// The Tidy page's report, read without doing anything.
    TidyReport,
    /// A tidy that does chores, from one of the Tidy page's buttons.
    TidyRun(Chores),
    /// The Tidy page's Download.
    Download,
    /// The report Home shows a machine's chores from: a look, never a run.
    HomeChores,
    /// New companion's `init`, Export's `export`, Import's `import` and its
    /// Delete the export's `export.remove`, and Find Tics' `tics`.
    Init,
    Export,
    Import,
    ExportRemove,
    Tics,
    /// The Toolbox's Check recall, on the machine its companion is on.
    Eval,
    /// A step of Move…, on the machine it runs on.
    Move,
    /// Restart Hermes' gateway…, on the machine that answers.
    GatewayRestart,
}

/// Whom a section of tidy's report is about.
pub fn whose(head: &TidyHead) -> String {
    match head {
        TidyHead::Companion { name, .. } => name.clone(),
        TidyHead::Unloaded { soul } => soul.rsplit('/').next().unwrap_or(soul).to_owned(),
        TidyHead::Lore { .. } => "The lore".into(),
    }
}

/// What a button of the Tidy page has tidy do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chores {
    /// Rebuilds stale vectors, writes queued lore lines, compacts.
    Apply,
    /// Sleeps on the nights left, on each companion's model.
    Sleep,
    /// Strikes the ledger lines that repeat their writer's own.
    Strike,
}

impl Chores {
    /// What this button would do about `chore` in the section `head`, as a
    /// line of its question; `None` when the chore is not this button's. A
    /// chore that failed in a run is tried again.
    pub fn line(self, head: &TidyHead, chore: &Chore) -> Option<String> {
        let who = whose(head);
        let lines = |n: usize| crate::text::plural(n, "line", "lines");
        Some(match (self, chore) {
            (Chores::Apply, Chore::StaleVectors) => format!("Rebuild {who}'s vectors"),
            (
                Chores::Apply,
                Chore::Skipped {
                    step: TidyStep::Rebuilding,
                    ..
                },
            ) => format!("Try again to rebuild {who}'s vectors"),
            (Chores::Apply, Chore::QueuedLore { lines: n }) => {
                format!("Write {} of {who}'s to the lore", lines(*n))
            }
            (Chores::Apply, Chore::FlushFailed { lines: n, .. }) => {
                format!("Try again to write {} of {who}'s to the lore", lines(*n))
            }
            (Chores::Apply, Chore::FreeSpace { bytes }) => format!(
                "Compact {who}'s database, giving back {}",
                crate::text::megabytes(*bytes)
            ),
            (
                Chores::Apply,
                Chore::Skipped {
                    step: TidyStep::Compacting,
                    ..
                },
            ) => format!("Try again to compact {who}'s database"),
            (Chores::Sleep, Chore::Unslept { nights }) => format!(
                "{who} sleeps on {}",
                crate::text::plural(*nights, "night", "nights")
            ),
            (Chores::Sleep, Chore::SleepFailed { .. }) => {
                format!("Try again to sleep on {who}'s nights")
            }
            (
                Chores::Strike,
                Chore::Repeated {
                    entry,
                    name,
                    line,
                    earlier,
                },
            ) => format!("{entry}: {name}'s [{line}], a repeat of [{earlier}]"),
            _ => return None,
        })
    }

    /// Whether this button does `chore`, a chore left in the report.
    pub fn does(self, chore: &Chore) -> bool {
        // Any head will do: only the chore decides.
        self.line(&TidyHead::Lore { dir: String::new() }, chore)
            .is_some()
    }

    /// What this button would do about the chores in `report`, a line each.
    pub fn in_report(self, report: &TidyReport) -> Vec<String> {
        report
            .sections
            .iter()
            .flat_map(|s| s.chores.iter().filter_map(|c| self.line(&s.head, c)))
            .collect()
    }
}

/// What the Lore page changed.
#[derive(Debug, Clone, PartialEq)]
pub enum LoreChange {
    Strike,
    /// A new entry, by its ID, opened once it is there.
    New(String),
    Redigest,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RepairKind {
    Freeze,
    Unfreeze,
    EndSession,
    Delete(Vec<i64>),
    Reread(usize),
    Rollback(i64),
    /// The persona choices: `soul.continue`, `soul.update`, `soul.fork`.
    Continue,
    Update,
    Fork,
    /// The Lore tab's: a note forgotten, and a strike of what it added.
    Forget,
    StrikeBy,
    /// The embedding model fetched, then the vectors rebuilt when `rebuild`.
    Download {
        rebuild: bool,
    },
    Reembed,
    /// A snapshot taken by hand, one put back by its name, and one deleted.
    Snapshot,
    Restore(String),
    RemoveSnapshot(String),
}

impl RepairKind {
    /// The words for one that did not go through.
    pub fn failed(&self) -> &'static str {
        match self {
            RepairKind::Update => "The update did not go through",
            RepairKind::Continue | RepairKind::Fork => "The choice did not go through",
            RepairKind::Forget | RepairKind::StrikeBy => "That did not go through",
            RepairKind::Download { .. } => "The download did not go through",
            RepairKind::Reembed => "The rebuild did not go through",
            RepairKind::Snapshot => "The snapshot was not taken",
            RepairKind::Restore(_) => "The restore did not go through",
            RepairKind::RemoveSnapshot(_) => "The snapshot was not deleted",
            _ => "The repair did not go through",
        }
    }
}

/// Where a machine's connection stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    /// Not started: scenes and tests, which run no processes.
    Idle,
    Connecting,
    Connected(Greeting),
    Failed(String),
    /// The two ends speak different protocols; nothing more is asked.
    Mismatch(String),
}

pub struct Machine {
    /// "This Mac", or the SSH target.
    pub name: String,
    pub remote: bool,
    pub link: Link,
    pub client: Option<Client<Purpose>>,
    pub companions: Data<Vec<Listed>>,
    /// The embedding model its config.toml names, and the files of it not there.
    pub model: Data<ModelState>,
    /// What Home lists, while Settings' Look for chores at launch is on.
    pub chores: Data<TidyReport>,
}

impl Machine {
    pub fn new(name: impl Into<String>, remote: bool) -> Self {
        Self {
            name: name.into(),
            remote,
            link: Link::Idle,
            client: None,
            companions: Data::default(),
            model: Data::default(),
            chores: Data::default(),
        }
    }

    /// Whether the clanka plugin for Hermes is installed there, as its
    /// `hello` said: a gateway there may have its companions open.
    pub fn hermes(&self) -> bool {
        matches!(&self.link, Link::Connected(g) if g.hermes)
    }

    /// The model's files missing here, as far as is known.
    pub fn model_missing(&self) -> bool {
        self.model
            .value
            .as_ref()
            .is_some_and(|m| !m.missing.is_empty())
    }

    /// Whether a rebuild must download the model first, from the last read
    /// of it: `None` while that read is out. A read that failed says no, and
    /// the rebuild is tried as it is.
    pub fn rebuild_downloads(&self) -> Option<bool> {
        if self.model.loading.is_some() {
            return None;
        }
        Some(self.model.error.is_none() && self.model_missing())
    }
}

/// Something read from a machine: what came last, whether a request for it is
/// out (its ID), and why the last one failed. What came last stays shown
/// while it is read again.
#[derive(Debug, Clone, PartialEq)]
pub struct Data<T> {
    pub value: Option<T>,
    pub loading: Option<u64>,
    pub error: Option<String>,
}

impl<T> Default for Data<T> {
    fn default() -> Self {
        Self {
            value: None,
            loading: None,
            error: None,
        }
    }
}

impl<T> Data<T> {
    pub fn ready(value: T) -> Self {
        Self {
            value: Some(value),
            ..Self::default()
        }
    }

    /// A request for it went out, or could not.
    pub fn asked(&mut self, sent: Result<u64, String>) {
        match sent {
            Ok(id) => {
                self.loading = Some(id);
                self.error = None;
            }
            Err(error) => {
                self.loading = None;
                self.error = Some(error);
            }
        }
    }

    pub fn got(&mut self, outcome: Result<T, String>) {
        self.loading = None;
        match outcome {
            Ok(value) => {
                self.value = Some(value);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Memories,
    Recall,
    Log,
    Soul,
    Lore,
    Doctor,
}

impl Tab {
    pub const ALL: [Tab; 7] = [
        Tab::Overview,
        Tab::Memories,
        Tab::Recall,
        Tab::Log,
        Tab::Soul,
        Tab::Lore,
        Tab::Doctor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Memories => "Memories",
            Tab::Recall => "Recall",
            Tab::Log => "Log",
            Tab::Soul => "Soul",
            Tab::Lore => "Lore",
            Tab::Doctor => "Doctor",
        }
    }
}

/// The Toolbox's tabs, a tool each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolboxTab {
    #[default]
    Tics,
    Recall,
}

impl ToolboxTab {
    pub const ALL: [ToolboxTab; 2] = [ToolboxTab::Tics, ToolboxTab::Recall];

    pub fn label(self) -> &'static str {
        match self {
            ToolboxTab::Tics => "Find tics",
            ToolboxTab::Recall => "Check recall",
        }
    }
}

/// How far back the Log reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
    Month,
    Everything,
}

impl Period {
    pub const ALL: [Period; 4] = [Period::Day, Period::Week, Period::Month, Period::Everything];

    pub fn label(self) -> &'static str {
        match self {
            Period::Day => "Last 24 hours",
            Period::Week => "Last 7 days",
            Period::Month => "Last 30 days",
            Period::Everything => "Everything",
        }
    }

    /// The `since` of a `doctor.log` asked at `now` (milliseconds).
    pub fn since(self, now: i64) -> Option<i64> {
        let days = match self {
            Period::Day => 1,
            Period::Week => 7,
            Period::Month => 30,
            Period::Everything => return None,
        };
        Some(now - days * 86_400_000)
    }
}

/// Which memories the Memories tab shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Filters {
    pub kind: Option<MemoryType>,
    pub level: Option<Level>,
    /// `None` shows both.
    pub status: Option<Status>,
    pub unsaid: bool,
}

impl Default for Filters {
    /// What the table opens on: what the companion holds now.
    fn default() -> Self {
        Self {
            kind: None,
            level: None,
            status: Some(Status::Active),
            unsaid: false,
        }
    }
}

/// A question asked before a repair. There is one at a time, so the size
/// of its largest variant costs nothing worth boxing for.
#[allow(clippy::large_enum_variant)]
pub enum Asking {
    EndSession,
    Delete {
        ids: Vec<i64>,
        plan: Data<Deletion>,
    },
    Reread {
        ids: Vec<i64>,
    },
    Rollback {
        entry: WriteEntry,
        plan: Data<RollbackPlan>,
        typed: TextEdit,
    },
    /// The persona choices, which need no doctor: nothing talks to the
    /// companion until one is made.
    Continue,
    Update,
    /// Archives the memory for good, so the name is typed, as for a rollback.
    Fork {
        typed: TextEdit,
    },
    /// Deletes a note for good; a released one's line stays in the ledger.
    Forget {
        note: LoreNote,
    },
    /// Strikes every line the companion added since `since`, counted first.
    StrikeBy {
        since: i64,
        period: Period,
        plan: Data<StruckBy>,
    },
    /// Rebuilds the vectors, after downloading the model when it is not there.
    Reembed,
    /// Puts back a snapshot, once its plan is in and the name is typed, as
    /// for a rollback.
    Restore {
        snapshot: Snapshot,
        plan: Data<RestorePlan>,
        typed: TextEdit,
    },
    /// Deletes a snapshot for good.
    RemoveSnapshot {
        snapshot: Snapshot,
    },
}

/// The repair at work, or how the last one went.
#[derive(Debug, Clone, PartialEq)]
pub enum Repair {
    Idle,
    Running {
        label: String,
        id: u64,
        cancellable: bool,
        /// The last progress about it, with how far it is when it says.
        progress: Option<Progress>,
    },
    Done {
        summary: String,
        notes: Vec<String>,
        /// Offers Restart Hermes' gateway…, where the plugin is installed:
        /// after a restore, or a rebuild that changed the model.
        gateway: bool,
    },
    /// What did not go through, and why.
    Failed {
        title: String,
        why: String,
    },
}

impl Repair {
    pub fn done(summary: impl Into<String>, notes: Vec<String>) -> Self {
        Repair::Done {
            summary: summary.into(),
            notes,
            gateway: false,
        }
    }

    pub fn running(label: impl Into<String>, id: u64, cancellable: bool) -> Self {
        Repair::Running {
            label: label.into(),
            id,
            cancellable,
            progress: None,
        }
    }

    pub fn failed(title: &str, why: impl Into<String>) -> Self {
        Repair::Failed {
            title: title.to_owned(),
            why: why.into(),
        }
    }
}

/// The companion being looked at and what has been read of it.
pub struct Open {
    pub key: CompanionKey,
    pub name: String,
    pub overview: Data<Overview>,
    pub memories: Data<Vec<Memory>>,
    pub issues: Data<Vec<FactIssue>>,
    pub log: Data<Vec<WriteEntry>>,
    pub period: Period,
    pub find: TextEdit,
    pub filters: Filters,
    /// The memories the table shows, as indices into `memories`, newest first.
    pub shown: Vec<usize>,
    pub table: TableState,
    /// The memory shown beside the table, and its history.
    pub opened: Option<i64>,
    pub detail: Data<Detail>,
    pub ticked: BTreeSet<i64>,
    pub query: TextEdit,
    /// The query the results are for.
    pub asked: String,
    pub found: Data<Found>,
    pub recall_table: TableState,
    pub log_table: TableState,
    /// The soul sections whose earlier versions are unfolded.
    pub earlier: HashSet<Section>,
    pub asking: Option<Asking>,
    pub repair: Repair,
    /// The Soul tab: what the lint says and the persona the chat model gets.
    pub lint: Data<Lint>,
    pub persona: Data<String>,
    /// The app's own Update failed. With the persona accepted and the memory
    /// still frozen, it stopped partway, and Update is offered as the retry.
    pub update_failed: bool,
    /// The Lore tab: the companion's notes, and how far back a strike goes.
    pub notes: Data<Vec<LoreNote>>,
    pub strike_period: Period,
    /// The overview was refused because the vectors are from another
    /// embedding model: the companion opens once they are rebuilt.
    pub stale_vectors: bool,
    /// The Doctor tab's snapshots, newest first.
    pub snapshots: Data<Vec<Snapshot>>,
}

impl Open {
    pub fn new(key: CompanionKey, name: impl Into<String>) -> Self {
        Self {
            key,
            name: name.into(),
            overview: Data::default(),
            memories: Data::default(),
            issues: Data::default(),
            log: Data::default(),
            period: Period::Week,
            find: TextEdit::new(""),
            filters: Filters::default(),
            shown: Vec::new(),
            table: TableState::new().key("memories"),
            opened: None,
            detail: Data::default(),
            ticked: BTreeSet::new(),
            query: TextEdit::new(""),
            asked: String::new(),
            found: Data::default(),
            recall_table: TableState::new().key("found"),
            log_table: TableState::new().key("writes"),
            earlier: HashSet::new(),
            asking: None,
            repair: Repair::Idle,
            lint: Data::default(),
            persona: Data::default(),
            update_failed: false,
            notes: Data::default(),
            strike_period: Period::Day,
            stale_vectors: false,
            snapshots: Data::default(),
        }
    }

    /// Whether an Update of the app's stopped partway: the persona accepted
    /// and the memory still frozen.
    pub fn update_stopped(&self) -> bool {
        self.update_failed
            && self
                .overview
                .value
                .as_ref()
                .is_some_and(|o| o.frozen && !o.persona_changed)
    }

    pub fn frozen(&self) -> bool {
        self.overview.value.as_ref().is_some_and(|o| o.frozen)
    }

    pub fn repairing(&self) -> bool {
        matches!(self.repair, Repair::Running { .. })
    }

    pub fn memory(&self, id: i64) -> Option<&Memory> {
        self.memories.value.as_ref()?.iter().find(|m| m.id == id)
    }

    /// The memories with a fact never said, from `doctor.check_facts`.
    pub fn unsaid(&self) -> HashSet<i64> {
        self.issues
            .value
            .iter()
            .flatten()
            .map(|issue| issue.memory)
            .collect()
    }

    /// Works out again which memories the table shows, newest first: after
    /// the memories, the facts never said or a filter changed.
    pub fn refilter(&mut self) {
        let Some(memories) = &self.memories.value else {
            self.shown.clear();
            return;
        };
        let unsaid = self.unsaid();
        let text = self.find.text.trim().to_lowercase();
        let number = text.strip_prefix('#').and_then(|n| n.parse::<i64>().ok());
        let has_text = |m: &Memory| {
            m.interpretation.to_lowercase().contains(&text)
                || m.facts.iter().any(|(name, value)| {
                    name.to_lowercase().contains(&text)
                        || crate::text::fact(value).to_lowercase().contains(&text)
                })
        };
        let f = &self.filters;
        let mut shown: Vec<usize> = (0..memories.len())
            .filter(|&i| {
                let m = &memories[i];
                f.kind.is_none_or(|k| m.kind == k)
                    && f.level.is_none_or(|l| m.level == l)
                    && f.status.is_none_or(|s| m.status == s)
                    && (!f.unsaid || unsaid.contains(&m.id))
                    && match number {
                        Some(n) => m.id == n,
                        None => text.is_empty() || has_text(m),
                    }
            })
            .collect();
        shown.sort_by_key(|&i| std::cmp::Reverse(memories[i].id));
        self.shown = shown;
    }

    /// The ticked memories `doctor.reinterpret` can take, and the ones left
    /// out: seared ones never change, and one citing no turns has nothing to
    /// re-read.
    pub fn rereadable(&self) -> Rereadable {
        let mut out = Rereadable::default();
        for &id in &self.ticked {
            let Some(m) = self.memory(id) else { continue };
            if m.level == Level::Seared {
                out.seared.push(id);
            } else if m.source_turns.is_empty() {
                out.uncited.push(id);
            } else {
                out.ids.push(id);
            }
        }
        out
    }

    /// Why the ticked memories cannot be re-read now, or `None` when they can.
    pub fn reread_block(&self) -> Option<String> {
        let overview = self.overview.value.as_ref()?;
        let eligible = self.rereadable().ids.len();
        if overview.model.is_none() {
            Some("Re-reading needs a [model] in config.toml.".into())
        } else if !overview.frozen {
            Some("Freeze first: memories are re-read only while nothing else writes.".into())
        } else if eligible == 0 {
            Some(
                "None of these can be re-read: seared memories never change, and the rest cite \
                 no turns."
                    .into(),
            )
        } else if eligible > REREAD_BATCH {
            Some(format!(
                "At most {REREAD_BATCH} memories are re-read at a time."
            ))
        } else {
            None
        }
    }

    /// Whether the question asked can be answered yes: a delete and a rollback
    /// once their plan is in, since that is what is agreed to, and a rollback
    /// only with the companion's name typed out.
    pub fn confirmable(&self) -> bool {
        if self.repairing() {
            return false;
        }
        match &self.asking {
            None => false,
            Some(Asking::EndSession) => true,
            Some(Asking::Delete { plan, .. }) => plan.value.is_some() && plan.loading.is_none(),
            Some(Asking::Reread { ids }) => !ids.is_empty(),
            Some(Asking::Continue | Asking::Update) => true,
            Some(Asking::Fork { typed }) => typed.text.trim() == self.name,
            Some(Asking::Forget { .. } | Asking::Reembed | Asking::RemoveSnapshot { .. }) => true,
            Some(Asking::Restore { plan, typed, .. }) => {
                plan.value.is_some()
                    && plan.loading.is_none()
                    && self.frozen()
                    && typed.text.trim() == self.name
            }
            Some(Asking::StrikeBy { plan, .. }) => {
                plan.loading.is_none() && plan.value.is_some_and(|p| p.struck > 0)
            }
            Some(Asking::Rollback { plan, typed, .. }) => {
                plan.value.is_some()
                    && plan.loading.is_none()
                    && self
                        .overview
                        .value
                        .as_ref()
                        .is_some_and(|o| typed.text.trim() == o.name)
            }
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Rereadable {
    pub ids: Vec<i64>,
    pub seared: Vec<i64>,
    pub uncited: Vec<i64>,
}

/// The most rewrites the Draft dialog offers; `clanka soul draft` defaults to 2.
pub const MAX_ROUNDS: usize = 5;

/// The Draft dialog: a new companion on `machine`, its soul.md written by the
/// machine's model from a brief.
pub struct Drafting {
    pub machine: String,
    pub name: TextEdit,
    pub brief: TextEdit,
    /// Most times the lint's warnings go back to the model.
    pub rounds: usize,
    /// The `soul.draft` at work.
    pub running: Option<u64>,
    pub error: Option<String>,
}

impl Drafting {
    pub fn new(machine: impl Into<String>) -> Self {
        Self {
            machine: machine.into(),
            name: TextEdit::new(""),
            brief: TextEdit::new(""),
            rounds: 2,
            running: None,
            error: None,
        }
    }

    pub fn ready(&self) -> bool {
        self.running.is_none()
            && !self.name.text.trim().is_empty()
            && !self.brief.text.trim().is_empty()
    }
}

/// New companion: `init` on `machine`, with the template's persona or the
/// body given.
pub struct Creating {
    pub machine: String,
    pub name: TextEdit,
    /// A persona of one's own, pasted or read from a file, in place of the template's.
    pub own: bool,
    pub body: TextEdit,
    /// The `init` at work, which downloads the model first when it is not there.
    pub running: Option<u64>,
    pub error: Option<String>,
}

impl Creating {
    pub fn new(machine: impl Into<String>) -> Self {
        Self {
            machine: machine.into(),
            name: TextEdit::new(""),
            own: false,
            body: TextEdit::new(""),
            running: None,
            error: None,
        }
    }

    pub fn ready(&self) -> bool {
        self.running.is_none()
            && !self.name.text.trim().is_empty()
            && (!self.own || !self.body.text.trim().is_empty())
    }
}

/// A directory to send to a machine: absolute, or under `~/`, as `clanka
/// rpc` takes it. Anything else would mean the server's working directory.
pub fn directory(typed: &str) -> Result<String, String> {
    let dir = typed.trim();
    if dir.starts_with('/') || dir.starts_with("~/") {
        Ok(dir.to_owned())
    } else {
        Err("Give the whole path: one starting with / or with ~/.".into())
    }
}

/// Export…: the open companion written to a new directory on its machine,
/// or, with `to`, moved to that machine.
pub struct Exporting {
    pub key: CompanionKey,
    pub name: String,
    pub dir: TextEdit,
    pub running: Option<u64>,
    pub error: Option<String>,
    pub to: Option<String>,
}

/// A step of Move, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveStep {
    /// The embedding model, on the machine moved to, when its files are not there.
    Download,
    /// Only when it was opened and is not frozen already.
    Freeze,
    Export,
    /// `scp`, from this Mac.
    Copy,
    Import,
    /// The copy on the machine moved to, which arrives frozen when Move froze
    /// the companion; only after an import that opened it.
    Unfreeze,
    /// Both export directories, once the import opened it.
    Remove,
}

/// Move…: the companion on `key.machine` copied to `to` step by step.
pub struct Moving {
    pub key: CompanionKey,
    pub name: String,
    pub to: String,
    pub steps: Vec<MoveStep>,
    /// The step at work, an index into `steps`; `steps.len()` once all ran.
    pub at: usize,
    /// The request at work, on the machine its step runs on.
    pub running: Option<u64>,
    /// The copy at work, on a thread of its own.
    pub copying: Option<crate::actions::Copying>,
    pub cancelled: bool,
    /// Move froze it, so a failure unfreezes it.
    pub froze: bool,
    /// It was frozen before the move, so it arrives frozen and stays so.
    pub frozen_before: bool,
    /// The export on the machine it came from, and its copy on `to`.
    pub from_dir: Option<String>,
    pub to_dir: Option<String>,
    pub imported: Option<Imported>,
    /// Each export directory deleted, by machine: what was left and kept, or why not.
    pub removed: Vec<(String, Result<ExportRemoved, String>)>,
    /// Why it stopped, once it did.
    pub failed: Option<String>,
    /// The unfreeze after a failure: at work, then how it went.
    pub unfreezing: Option<u64>,
    pub unfroze: Option<Result<(), String>>,
    /// How the unfreeze of the copy on `to` went.
    pub thawed: Option<Result<(), String>>,
    /// Delete what it left…: asked, then each deletion at work, by machine.
    pub asking_leftovers: bool,
    pub deleting: Vec<(String, u64)>,
}

impl Moving {
    pub fn step(&self) -> Option<MoveStep> {
        self.steps.get(self.at).copied()
    }

    /// The machine the step at work runs on.
    pub fn step_machine(&self) -> &str {
        match self.step() {
            Some(MoveStep::Download | MoveStep::Import | MoveStep::Unfreeze) => &self.to,
            Some(MoveStep::Remove) if self.removed.is_empty() => &self.to,
            _ => &self.key.machine,
        }
    }

    /// Whether it is over: done, or stopped and its unfreeze answered.
    pub fn over(&self) -> bool {
        self.unfreezing.is_none() && (self.failed.is_some() || self.at >= self.steps.len())
    }

    /// Whether Cancel can still stop it: until the import copies the database,
    /// which the import's own cancel rule covers.
    pub fn cancellable(&self) -> bool {
        !self.over()
            && self.failed.is_none()
            && !self.cancelled
            && self.step().is_some_and(|s| {
                matches!(
                    s,
                    MoveStep::Download
                        | MoveStep::Freeze
                        | MoveStep::Export
                        | MoveStep::Copy
                        | MoveStep::Import
                )
            })
    }

    /// The export directories still in place, each with its machine: the one
    /// written on `key.machine`, and its copy on `to` once the copy began.
    /// One deleted since is not left.
    pub fn left(&self) -> Vec<(String, String)> {
        let copied = self
            .steps
            .iter()
            .position(|s| *s == MoveStep::Copy)
            .is_some_and(|copy| self.at >= copy);
        let mut left = Vec::new();
        if let Some(dir) = &self.from_dir {
            left.push((self.key.machine.clone(), dir.clone()));
        }
        if let Some(dir) = self.to_dir.as_ref().filter(|_| copied) {
            left.push((self.to.clone(), dir.clone()));
        }
        left.retain(|(machine, _)| !self.removed.iter().any(|(m, r)| m == machine && r.is_ok()));
        left
    }

    /// Whether Delete what it left… is offered: once the move is over, however
    /// it ended, while an export directory is left.
    pub fn offers_cleanup(&self) -> bool {
        self.over() && self.deleting.is_empty() && !self.left().is_empty()
    }
}

/// Import… on a machine, and once it is done, what came of it.
pub struct Importing {
    pub machine: String,
    pub dir: TextEdit,
    pub running: Option<u64>,
    pub error: Option<String>,
    pub imported: Option<Imported>,
    /// The directory it was imported from, for Delete the export….
    pub from: String,
    pub removal: Removal,
}

/// Delete the export…, after an import that opened.
#[derive(Debug, Clone, PartialEq)]
pub enum Removal {
    None,
    Asking,
    Running(u64),
    Done(ExportRemoved),
    Failed(String),
}

impl Importing {
    pub fn new(machine: impl Into<String>, dir: &str) -> Self {
        Self {
            machine: machine.into(),
            dir: TextEdit::new(dir),
            running: None,
            error: None,
            imported: None,
            from: String::new(),
            removal: Removal::None,
        }
    }
}

/// The Toolbox's Check recall: a cases file run against one companion that
/// has a memory, on the machine it is on, as `clanka eval` runs it.
pub struct RecallCheck {
    pub machine: String,
    pub companion: Option<Uuid>,
    pub cases: TextEdit,
    pub report: Data<EvalReport>,
    /// Why a file chosen on this Mac could not be read.
    pub error: Option<String>,
}

/// Find Tics…: replies pasted one at a time, read by This Mac's `clanka rpc`.
pub struct Tics {
    pub reply: TextEdit,
    pub found: Data<Vec<ReplyTics>>,
}

/// Restart Hermes' gateway… on `machine`: asked while `done` has nothing,
/// then the restart, then what it restarted or why not.
pub struct Restarting {
    pub machine: String,
    pub done: Data<GatewayRestarted>,
}

/// The add-machine dialog.
pub struct Adding {
    pub target: TextEdit,
    /// The `Host` names of `~/.ssh/config`.
    pub suggestions: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Selected {
    Companion(CompanionKey),
    /// A machine's lore, by the machine's name.
    Lore(String),
    /// A machine's Tidy page, by the machine's name.
    Tidy(String),
    /// The app's own tools, which no one machine owns: Find tics.
    Toolbox,
}

/// What needs looking after on a machine: tidy's report, and the chores
/// done from it.
pub struct TidyPage {
    pub machine: String,
    pub report: Data<TidyReport>,
    /// The one companion the report is about; every one and the lore when `None`.
    pub companion: Option<Uuid>,
    pub asking: Option<Chores>,
    /// The download or the chores at work, or how the last went.
    pub status: Repair,
}

impl TidyPage {
    pub fn new(machine: impl Into<String>) -> Self {
        Self {
            machine: machine.into(),
            report: Data::default(),
            companion: None,
            asking: None,
            status: Repair::Idle,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.status, Repair::Running { .. })
    }

    /// Whether a button may ask: the report it shows is in, not being read
    /// again, and has something for it.
    pub fn offers(&self, chores: Chores) -> bool {
        !self.busy()
            && self.report.loading.is_none()
            && self
                .report
                .value
                .as_ref()
                .is_some_and(|r| !chores.in_report(r).is_empty())
    }
}

/// A machine's lore: its entries, what the lint says, and the entry open.
pub struct LorePage {
    pub machine: String,
    pub index: Data<LoreIndex>,
    pub lint: Data<LoreLint>,
    pub table: TableState,
    pub opened: Option<String>,
    pub entry: Data<LoreEntry>,
    pub asking: Option<LoreAsking>,
    /// The change at work, or how the last one went.
    pub status: Repair,
}

impl LorePage {
    pub fn new(machine: impl Into<String>) -> Self {
        Self {
            machine: machine.into(),
            index: Data::default(),
            lint: Data::default(),
            table: TableState::new().key("entries"),
            opened: None,
            entry: Data::default(),
            asking: None,
            status: Repair::Idle,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.status, Repair::Running { .. })
    }

    /// Whether the question asked can be answered yes.
    pub fn confirmable(&self) -> bool {
        !self.busy()
            && match &self.asking {
                None => false,
                Some(LoreAsking::Strike { .. }) => true,
                Some(LoreAsking::New { id, .. }) => !id.text.trim().is_empty(),
                Some(LoreAsking::Redigest { companion, .. }) => companion.is_some(),
            }
    }
}

/// A question the Lore page asks before a change. There is one at a time,
/// as with `Asking`.
#[allow(clippy::large_enum_variant)]
pub enum LoreAsking {
    Strike {
        entry: String,
        line: LoreLine,
    },
    New {
        id: TextEdit,
        title: TextEdit,
    },
    /// On whose model; only companions that were opened have one to run.
    Redigest {
        entry: String,
        companion: Option<Uuid>,
    },
}

pub struct App {
    pub waker: Option<Waker>,
    /// Set when the window is ready. Until then (and always in scenes and
    /// tests) the app starts no process and reads or writes no file.
    pub live: bool,
    /// The accent's step in its drift (`view::accent`), 0 the brand's own.
    pub accent: usize,
    /// The family behind the sans slot now, so the poll sets it only on a change.
    pub sans: &'static str,
    pub machines: Vec<Machine>,
    /// Where the SSH targets are kept. Set when the window is ready, so
    /// scenes and tests neither read nor write it.
    pub machines_file: Option<PathBuf>,
    pub sidebar: PaneState,
    pub selected: Option<Selected>,
    pub open: Option<Open>,
    /// The Lore page, while a machine's lore is selected.
    pub lore: Option<LorePage>,
    /// The Tidy page, while a machine's Tidy is selected.
    pub tidy: Option<TidyPage>,
    pub tab: Tab,
    /// The companions the doctor switch is on for. Off at launch, never saved.
    pub doctor: HashSet<CompanionKey>,
    pub adding: Option<Adding>,
    /// The Draft dialog, while it is open.
    pub drafting: Option<Drafting>,
    /// Whether Settings' Theme menu is open.
    pub theme_menu: bool,
    /// The machine whose + menu is open.
    pub add_menu: Option<String>,
    pub creating: Option<Creating>,
    pub exporting: Option<Exporting>,
    pub moving: Option<Moving>,
    /// How Move copies an export between machines: `scp`, or a test's own.
    pub copy: crate::actions::CopyFn,
    pub importing: Option<Importing>,
    pub tics: Option<Tics>,
    pub recall_check: Option<RecallCheck>,
    /// The Toolbox's tab shown; kept while the app runs.
    pub toolbox_tab: ToolboxTab,
    /// Restart Hermes' gateway…: its question, then the restart and how it went.
    pub gateway: Option<Restarting>,
    /// Which drop-down menu is open.
    pub menu: Option<&'static str>,
    /// What a text field edits when what it belonged to has just gone.
    pub scratch: TextEdit,
    /// The update badge: a newer release, or the upgrade to it.
    pub update: Option<crate::update::Update>,
    pub update_task: Option<crate::update::Task>,
    /// A failed update's Details are open.
    pub update_details: bool,
    /// The soul.md or lore entry being edited in the user's own editor, one
    /// at a time.
    pub editing: Option<crate::editor::Edit>,
    /// Where an edit's private copy goes; set when the window is ready, and
    /// by tests, so a scene writes nothing.
    pub edits_dir: Option<PathBuf>,
    /// The login shell's VISUAL, EDITOR and PATH, asked once.
    pub shell_env: Option<crate::editor::ShellEnv>,
    /// Settings' Editor field.
    pub editor_field: TextEdit,
    /// `clanka soul guide`, shown in a dialog.
    pub guide: Option<Data<String>>,
    /// The Hermes plugin is installed, so updating restarts its gateway.
    /// Looked at once, at launch (`update::check`).
    pub hermes: bool,
    /// What a check from the menu found when there was no update, shown
    /// until closed.
    pub checked: Option<crate::update::Checked>,
    /// Whether that check was asked for from Settings' About, which then shows the answer.
    pub checked_in_settings: bool,
    /// Sets the app menu's update item; None until the window is up.
    pub menu_bar: Option<rune::AppHandle<App>>,
    /// What that item last said, and whether it could be picked.
    pub menu_shown: Option<(String, bool)>,
    /// What Settings keeps, and where (set when the window is ready).
    pub prefs: crate::prefs::Prefs,
    pub prefs_file: Option<PathBuf>,
    /// The Settings window while it is open, and the tab it shows.
    pub settings: Option<rune::WindowHandle>,
    pub settings_tab: SettingsTab,
    /// The package open in Settings › Licenses, one at a time as on the docs' page.
    pub license_open: Option<String>,
    /// The machine open in Settings › Machines, its details shown, one at a time.
    pub machine_open: Option<String>,
}

/// The tabs of the Settings window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    General,
    Machines,
    About,
    Licenses,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 4] = [Self::General, Self::Machines, Self::About, Self::Licenses];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Machines => "Machines",
            Self::About => "About",
            Self::Licenses => "Licenses",
        }
    }
}

impl App {
    /// The login shell's PATH, for running the `ssh` and `scp` a terminal
    /// runs. Only a live app asks the shell.
    pub fn shell_path(&mut self) -> Option<String> {
        if !self.live {
            return None;
        }
        self.shell_env
            .get_or_insert_with(crate::editor::ShellEnv::ask)
            .path
            .clone()
    }

    pub fn new() -> Self {
        Self {
            waker: None,
            live: false,
            accent: 0,
            sans: jfalava_ui_rune::FAMILIES.0,
            machines: vec![Machine::new(crate::machines::THIS_MAC, false)],
            machines_file: None,
            sidebar: PaneState::new(250.0).range(200.0, 400.0),
            selected: None,
            open: None,
            lore: None,
            tidy: None,
            tab: Tab::Overview,
            doctor: HashSet::new(),
            adding: None,
            drafting: None,
            theme_menu: false,
            add_menu: None,
            creating: None,
            exporting: None,
            moving: None,
            copy: crate::actions::scp,
            importing: None,
            tics: None,
            recall_check: None,
            toolbox_tab: ToolboxTab::default(),
            gateway: None,
            menu: None,
            scratch: TextEdit::new(""),
            update: None,
            update_task: None,
            update_details: false,
            hermes: false,
            editing: None,
            edits_dir: None,
            shell_env: None,
            editor_field: TextEdit::new(""),
            guide: None,
            checked: None,
            checked_in_settings: false,
            menu_bar: None,
            menu_shown: None,
            prefs: crate::prefs::Prefs::default(),
            prefs_file: None,
            settings: None,
            settings_tab: SettingsTab::General,
            license_open: None,
            machine_open: None,
        }
    }

    pub fn machine(&self, name: &str) -> Option<&Machine> {
        self.machines.iter().find(|m| m.name == name)
    }

    pub fn machine_mut(&mut self, name: &str) -> Option<&mut Machine> {
        self.machines.iter_mut().find(|m| m.name == name)
    }

    /// Whether the windows draw dark, given whether macOS is.
    pub fn dark(&self, system_dark: bool) -> bool {
        self.prefs.appearance.dark(system_dark)
    }

    /// The sidebar's entry for a companion, from its machine's list.
    pub fn listed(&self, key: &CompanionKey) -> Option<&Listed> {
        self.machine(&key.machine)?
            .companions
            .value
            .as_ref()?
            .iter()
            .find(|l| l.id == Some(key.companion))
    }

    /// Whether a companion has a database: one never opened has none, and the
    /// persona choices, which open it, would answer that it is not there.
    pub fn ever_opened(&self, key: &CompanionKey) -> bool {
        self.listed(key).is_some_and(|l| l.db_bytes.is_some())
    }

    /// Whether the open companion's question can be answered yes: as
    /// `Open::confirmable`, and a rebuild only with the doctor on and once the
    /// model's state is in, since that decides whether it downloads the model
    /// first.
    pub fn confirmable(&self) -> bool {
        let Some(open) = &self.open else {
            return false;
        };
        open.confirmable()
            && (!matches!(open.asking, Some(Asking::Reembed))
                || self.doctor_on()
                    && self
                        .machine(&open.key.machine)
                        .is_none_or(|m| m.rebuild_downloads().is_some()))
    }

    /// Whether repairs are on for the companion being looked at.
    pub fn doctor_on(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|o| self.doctor.contains(&o.key))
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}
