use crate::model::Level;
use std::path::PathBuf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "{0} is not a companion database this version reads: it may be an encrypted one, which \
         clanka made up to 0.15 and only those versions open"
    )]
    NotADatabase(PathBuf),
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error(
        "database {path} has schema version {found}, newer than this build supports ({supported})"
    )]
    SchemaTooNew {
        path: PathBuf,
        found: i64,
        supported: i64,
    },
    #[error("{path} is in journal mode {mode}; WAL is required so several processes can share it")]
    NoWal { path: PathBuf, mode: String },
    #[error(
        "{0} was replaced or deleted while this companion was open; restart whatever has the \
         companion open to take up the file there now, such as a restored snapshot. If it was \
         deleted, put it back first: a restart without it starts an empty memory"
    )]
    DatabaseGone(PathBuf),
    /// Windows will not replace a database another process has open.
    #[error(
        "another program has {0} open, such as the Hermes gateway, `clanka chat` or `clanka mcp`; \
         nothing was restored. Stop it, then restore again"
    )]
    InUse(PathBuf),
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid soul: {0}")]
    Soul(String),
    #[error("database belongs to companion {stored}, but the soul says {soul}")]
    CompanionMismatch {
        stored: uuid::Uuid,
        soul: uuid::Uuid,
    },
    #[error(
        "vectors were built with {stored}, but the embedder is {current}; run the doctor to re-embed"
    )]
    EmbedderChanged { stored: String, current: String },
    #[error("memory writes are frozen by the doctor")]
    Frozen,
    #[error("the doctor works only while writes are frozen; freeze first")]
    NotFrozen,
    /// A write only the user may make out of character, made outside it.
    #[error("this is done only out of character (`/ooc`), and memory is not out of character")]
    NotOutOfCharacter,
    #[error("this companion is archived and read-only")]
    Archived,
    #[error(
        "the persona changed; resolve it with `clanka soul continue`, `update` or `fork`, then \
         reopen the companion"
    )]
    PersonaUnresolved,
    #[error("session {0} has ended")]
    SessionClosed(i64),
    #[error("memory {0} not found")]
    NotFound(i64),
    #[error(
        "near-duplicate of memory {existing} (similarity {similarity:.2}); supersede it instead, or leave it if it is seared"
    )]
    Duplicate { existing: i64, similarity: f32 },
    #[error("the companion can only raise a level, not lower it from {current:?} to {requested:?}")]
    LevelDown { current: Level, requested: Level },
    #[error("memory {0} is seared and never changes")]
    Seared(i64),
    #[error("invalid write: {0}")]
    Invalid(String),
    /// A write refused by a named rule. The rule is a word diagnostics may
    /// record, so a refusal can be told from another without the message.
    #[error("invalid write: {1}")]
    Rule(&'static str, String),
    #[error("lore: {0}")]
    Lore(String),
    #[error(
        "the lore this companion reads has errors; fix them (`clanka lore lint` lists them), then \
         reopen the companion:\n{}",
        .0.join("\n")
    )]
    LoreInvalid(Vec<String>),
    /// config.toml that doesn't parse, or that sets something it can't.
    #[error("config.toml has an error: {0}")]
    ConfigInvalid(String),
    #[error("embedder: {0}")]
    Embedder(String),
    #[error("llm: {0}")]
    Llm(String),
    /// Stopped by its caller before it changed anything.
    #[error("cancelled")]
    Cancelled,
}
