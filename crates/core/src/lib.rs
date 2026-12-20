//! Companion memory engine.
//!
//! The core has no transport, no async runtime and no network code. Front ends
//! (CLI, PyO3, MCP, HTTP) sit on top and supply the outside world through the
//! traits in [`deps`]. Design: <https://ampcode.com/artifacts/companion-memory-design-4701080c-42d4-44c3-ac9e-95679849e8ae>

mod actions;
mod companion;
pub mod context;
mod db;
pub mod deps;
pub mod diagnostics;
pub mod doctor;
pub mod dream;
mod error;
pub mod lore;
pub mod memory;
pub mod model;
pub mod ooc;
pub mod recall;
pub mod sleep;
pub mod snapshot;
pub mod soul;
pub mod state;
pub mod tics;
pub mod writer;

pub use companion::{
    Companion, MEMORY_TOKENS, PersonaStatus, RestorePlan, Restored, SESSION_TOKENS, Storage,
};
pub use context::{Context, Fatigue, TimeAway, Turn};
pub use deps::Deps;
pub use doctor::{DeleteAll, Rollback};
pub use dream::WakeReport;
pub use error::{Error, Result};
pub use lore::Lore;
pub use memory::{Consolidated, Deleted, Deletion, Memory, MemoryDraft, MemoryVersion, SourceTurn};
pub use recall::{Ranking, Recalled};
pub use sleep::SleepReport;
pub use state::{Mood, SectionVersion};
pub use writer::{Reflection, ToolOutcome};
