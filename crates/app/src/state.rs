//! What the app holds: the machines and their connections, the companion
//! being looked at and what has been read of it, and the repair at work.
//! Requests go out and answers come back in `actions.rs`.

use crate::rpc::Client;
use clanka_protocol::Greeting;
use clanka_protocol::model::{
    Deletion, Detail, FactIssue, Found, Level, Listed, Memory, MemoryType, Overview, RollbackPlan,
    Section, Status, WriteEntry,
};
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
    Repair(Uuid, RepairKind),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RepairKind {
    Freeze,
    Unfreeze,
    EndSession,
    Delete(Vec<i64>),
    Reread(usize),
    Rollback(i64),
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
}

impl Machine {
    pub fn new(name: impl Into<String>, remote: bool) -> Self {
        Self {
            name: name.into(),
            remote,
            link: Link::Idle,
            client: None,
            companions: Data::default(),
        }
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
    Doctor,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Overview,
        Tab::Memories,
        Tab::Recall,
        Tab::Log,
        Tab::Doctor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Memories => "Memories",
            Tab::Recall => "Recall",
            Tab::Log => "Log",
            Tab::Doctor => "Doctor",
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
}

/// The repair at work, or how the last one went.
#[derive(Debug, Clone, PartialEq)]
pub enum Repair {
    Idle,
    Running {
        label: String,
        id: u64,
        cancellable: bool,
    },
    Done {
        summary: String,
        notes: Vec<String>,
    },
    Failed(String),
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
        }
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
}

pub struct App {
    pub waker: Option<Waker>,
    /// Set when the window is ready. Until then (and always in scenes and
    /// tests) the app starts no process and reads or writes no file.
    pub live: bool,
    pub machines: Vec<Machine>,
    /// Where the SSH targets are kept. Set when the window is ready, so
    /// scenes and tests neither read nor write it.
    pub machines_file: Option<PathBuf>,
    pub sidebar: PaneState,
    pub selected: Option<Selected>,
    pub open: Option<Open>,
    pub tab: Tab,
    /// The companions the doctor switch is on for. Off at launch, never saved.
    pub doctor: HashSet<CompanionKey>,
    pub adding: Option<Adding>,
    /// Which drop-down menu is open.
    pub menu: Option<&'static str>,
    /// What a text field edits when what it belonged to has just gone.
    pub scratch: TextEdit,
    /// The update badge: a newer release, or the upgrade to it.
    pub update: Option<crate::update::Update>,
    pub update_task: Option<crate::update::Task>,
    /// A failed update's Details are open.
    pub update_details: bool,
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
    /// The zoom the Settings window draws at: `prefs.zoom` once a change to it is done.
    pub settings_zoom: f32,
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
    pub fn new() -> Self {
        Self {
            waker: None,
            live: false,
            machines: vec![Machine::new(crate::machines::THIS_MAC, false)],
            machines_file: None,
            sidebar: PaneState::new(250.0).range(200.0, 400.0),
            selected: None,
            open: None,
            tab: Tab::Overview,
            doctor: HashSet::new(),
            adding: None,
            menu: None,
            scratch: TextEdit::new(""),
            update: None,
            update_task: None,
            update_details: false,
            hermes: false,
            checked: None,
            checked_in_settings: false,
            menu_bar: None,
            menu_shown: None,
            prefs: crate::prefs::Prefs::default(),
            prefs_file: None,
            settings: None,
            settings_tab: SettingsTab::General,
            license_open: None,
            settings_zoom: 1.0,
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
        self.prefs.theme.dark(system_dark)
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
