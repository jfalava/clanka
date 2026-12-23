//! The lore grants of a soul.md that lead nowhere.

use clanka_core::soul::Soul;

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
