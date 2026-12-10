//! Where things live and how a companion handle is put together: the key from
//! the Secret Service or a key file, the local embedding model, the
//! companion's model and config.toml's tuning.

use crate::diagnostics::Log;
use crate::llm::{NoModel, OpenAiModel};
use anyhow::{Context, Result, bail};
use clanka_core::deps::{Embedder, EmbeddingModel, FastEmbedder, KeySource, Llm, Rng, SystemClock};
use clanka_core::diagnostics::{Event, Recorder, ms_since};
use clanka_core::soul::Soul;
use clanka_core::{Companion, Deps, PersonaStatus, Ranking};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// Secret Service entries are `clanka` / `<companion id>`, and `clanka` /
/// [`UPLOAD_TOKEN_ENTRY`] for the diagnostics upload token; in Windows
/// Credential Manager they are `<companion id>.clanka` and
/// `diagnostics-upload-token.clanka`.
const KEYRING_SERVICE: &str = "clanka";
const UPLOAD_TOKEN_ENTRY: &str = "diagnostics-upload-token";

/// [`Embedding::Nomic`]'s `duplicate_similarity`, tuned on restatements of
/// the recall eval's memories against the distinct memories nearest them.
const NOMIC_DUPLICATE_SIMILARITY: f32 = 0.87;

/// The local model that turns text into vectors for recall. Its ID is stored
/// with every vector: a companion whose vectors came from another model
/// refuses to open until `clanka doctor reembed` rebuilds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Embedding {
    /// The small English MiniLM (see the design's embedding benchmark).
    #[default]
    English,
    /// The multilingual MiniLM, for conversations in other languages: about
    /// ten times the download and slower per text.
    Multilingual,
    /// nomic-embed-text-v1.5, a larger English model that recalls better:
    /// about 550 MB to download. On a Mac mini a query took about 33 ms and a
    /// process held about 1.8 GB; on a 4-core ARM server a reembed of 570
    /// memories took 9 minutes.
    Nomic,
}

impl Embedding {
    /// The setting's value in config.toml.
    pub fn setting(self) -> &'static str {
        match self {
            Self::English => "english",
            Self::Multilingual => "multilingual",
            Self::Nomic => "nomic",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::English => "all-MiniLM-L6-v2-q",
            Self::Multilingual => "paraphrase-multilingual-MiniLM-L12-v2-q",
            Self::Nomic => "nomic-embed-text-v1.5",
        }
    }

    fn model(self) -> EmbeddingModel {
        match self {
            Self::English => EmbeddingModel::AllMiniLML6V2Q,
            Self::Multilingual => EmbeddingModel::ParaphraseMLMiniLML12V2Q,
            Self::Nomic => EmbeddingModel::NomicEmbedTextV15,
        }
    }

    /// `[recall] min_relevance` when config.toml leaves it out. Each model
    /// spreads its similarities differently: nomic scores unrelated text
    /// about as high as MiniLM scores related text. Nomic's was tuned on a
    /// recall eval of 240 memories and 72 labelled messages.
    pub fn min_relevance(self) -> f64 {
        match self {
            Self::English | Self::Multilingual => Ranking::default().min_relevance,
            Self::Nomic => 0.6,
        }
    }

    /// `[embedding] duplicate_similarity` when config.toml leaves it out.
    pub fn duplicate_similarity(self) -> f32 {
        match self {
            Self::English | Self::Multilingual => clanka_core::memory::DUPLICATE_SIMILARITY,
            Self::Nomic => NOMIC_DUPLICATE_SIMILARITY,
        }
    }

    /// Where the files are downloaded from: one fixed revision, so the files
    /// are the ones the checksums in [`Self::files`] are for.
    pub fn repo(self) -> &'static str {
        match self {
            Self::English => {
                "https://huggingface.co/Xenova/all-MiniLM-L6-v2/resolve/751bff37182d3f1213fa05d7196b954e230abad9"
            }
            Self::Multilingual => {
                "https://huggingface.co/Qdrant/paraphrase-multilingual-MiniLM-L12-v2-onnx-Q/resolve/faf4aa4225822f3bc6376869cb1164e8e3feedd0"
            }
            Self::Nomic => {
                "https://huggingface.co/nomic-ai/nomic-embed-text-v1.5/resolve/e9b6763023c676ca8431644204f50c2b100d9aab"
            }
        }
    }

    /// The files fastembed uses for the model, as (local name, path in the
    /// repo, SHA-256). A changed vector model would silently stop matching
    /// every stored vector, so a file that isn't the expected one is refused.
    pub fn files(self) -> [(&'static str, &'static str, &'static str); 5] {
        match self {
            Self::English => [
                (
                    "model.onnx",
                    "onnx/model_quantized.onnx",
                    "afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1",
                ),
                (
                    "tokenizer.json",
                    "tokenizer.json",
                    "da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0",
                ),
                (
                    "config.json",
                    "config.json",
                    "7135149f7cffa1a573466c6e4d8423ed73b62fd2332c575bf738a0d033f70df7",
                ),
                (
                    "special_tokens_map.json",
                    "special_tokens_map.json",
                    "b6d346be366a7d1d48332dbc9fdf3bf8960b5d879522b7799ddba59e76237ee3",
                ),
                (
                    "tokenizer_config.json",
                    "tokenizer_config.json",
                    "9261e7d79b44c8195c1cada2b453e55b00aeb81e907a6664974b4d7776172ab3",
                ),
            ],
            Self::Multilingual => [
                (
                    "model.onnx",
                    "model_optimized.onnx",
                    "634d0f66c29dc934c8fa72b8a4fe91dd4d420a22f1d82a241058d4316e659a99",
                ),
                (
                    "tokenizer.json",
                    "tokenizer.json",
                    "fa685fc160bbdbab64058d4fc91b60e62d207e8dc60b9af5c002c5ab946ded00",
                ),
                (
                    "config.json",
                    "config.json",
                    "c8ec081fdad2df991bf5abbf18418fec7a5cdaa421f60ffb060a30040b8c376f",
                ),
                (
                    "special_tokens_map.json",
                    "special_tokens_map.json",
                    "8c785abebea9ae3257b61681b4e6fd8365ceafde980c21970d001e834cf10835",
                ),
                (
                    "tokenizer_config.json",
                    "tokenizer_config.json",
                    "0666eebf692422757e1dddf3c9fb1ded73ba3dc726c5828671fc89e45bf3609f",
                ),
            ],
            Self::Nomic => [
                (
                    "model.onnx",
                    "onnx/model.onnx",
                    "147d5aa88c2101237358e17796cf3a227cead1ec304ec34b465bb08e9d952965",
                ),
                (
                    "tokenizer.json",
                    "tokenizer.json",
                    "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
                ),
                (
                    "config.json",
                    "config.json",
                    "9ab00bd92cee80a569f708140b7b6c1661a65891ff3765b1519e181ba2f2c92b",
                ),
                (
                    "special_tokens_map.json",
                    "special_tokens_map.json",
                    "5d5b662e421ea9fac075174bb0688ee0d9431699900b90662acd44b2a350503a",
                ),
                (
                    "tokenizer_config.json",
                    "tokenizer_config.json",
                    "d7e0000bcc80134debd2222220427e6bf5fa20a669f40a0d0d1409cc18e0a9bc",
                ),
            ],
        }
    }

    /// Where the model's files live.
    pub fn dir(self, paths: &Paths) -> PathBuf {
        paths.models.join(self.id())
    }
}

pub struct Paths {
    pub config: PathBuf,
    pub souls: PathBuf,
    pub data: PathBuf,
    /// One directory per embedding model.
    pub models: PathBuf,
}

impl Paths {
    /// Under `$CLANKA_HOME` when it is set, else the platform's places.
    pub fn get() -> Result<Self> {
        Self::under(std::env::var_os("CLANKA_HOME"))
    }

    /// `home` is `$CLANKA_HOME`: its `config` and `data`, when it is set and
    /// not empty. Otherwise the platform's local directories, which are the
    /// usual ones on Linux and macOS and keep clanka out of the roaming
    /// profile on Windows.
    fn under(home: Option<std::ffi::OsString>) -> Result<Self> {
        let (config, data) = match home.filter(|home| !home.is_empty()) {
            Some(home) => {
                let home = PathBuf::from(home);
                (home.join("config"), home.join("data"))
            }
            None => {
                let dirs = directories::ProjectDirs::from("", "", "clanka")
                    .context("no home directory to put clanka's files in")?;
                (
                    dirs.config_local_dir().to_owned(),
                    dirs.data_local_dir().to_owned(),
                )
            }
        };
        Ok(Self {
            souls: config.join("souls"),
            models: data.join("models"),
            config,
            data,
        })
    }

    pub fn config_file(&self) -> PathBuf {
        self.config.join("config.toml")
    }

    /// The soul.md of every companion set up here, sorted by path.
    pub fn soul_files(&self) -> Result<Vec<PathBuf>> {
        let entries = match std::fs::read_dir(&self.souls) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", self.souls.display())),
        };
        let mut souls = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "md") {
                souls.push(path);
            }
        }
        souls.sort();
        Ok(souls)
    }
}

/// `~/.config/clanka/config.toml`. Every part is optional.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub model: Option<ModelConfig>,
    /// What one companion runs on instead of `[model]`'s, by its id:
    /// `[companions.<id>]`.
    #[serde(default)]
    pub companions: HashMap<Uuid, CompanionConfig>,
    #[serde(default)]
    pub embedding: EmbeddingConfig,
    /// Recall's tuning; [`Self::ranking`] is what a companion recalls with.
    #[serde(default)]
    pub recall: RecallConfig,
    #[serde(default)]
    pub keys: KeysConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub diagnostics: DiagnosticsConfig,
    #[serde(default)]
    pub session: SessionConfig,
    #[serde(default)]
    pub memory: MemoryConfig,
    #[serde(default)]
    pub lore: LoreConfig,
    #[serde(default)]
    pub snapshots: SnapshotsConfig,
}

/// How many of the snapshots taken without being asked (by tidy, a restore,
/// a deleted export) each companion keeps. Ones taken by hand stay.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotsConfig {
    /// The newest this many; 0 takes none.
    #[serde(default = "snapshots_kept")]
    pub keep: usize,
}

impl Default for SnapshotsConfig {
    fn default() -> Self {
        Self {
            keep: snapshots_kept(),
        }
    }
}

fn snapshots_kept() -> usize {
    3
}

/// Where the lore lives and how much of it a turn shows, for every companion
/// on this machine. Which entries each one reads is its soul's `lore` grants.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreConfig {
    /// The lore directory; `lore/` beside `souls/` unless set. A relative
    /// path is relative to the config directory.
    pub dir: Option<PathBuf>,
    /// Estimated tokens of lore a turn may show, apart from the memory budget
    /// and the conversation's allowance.
    #[serde(default = "lore_tokens")]
    pub tokens: usize,
}

impl Default for LoreConfig {
    fn default() -> Self {
        Self {
            dir: None,
            tokens: lore_tokens(),
        }
    }
}

fn lore_tokens() -> usize {
    clanka_core::lore::LORE_TOKENS
}

/// `[recall]`: any of [`Ranking`]'s fields; the rest keep their defaults, but
/// `min_relevance` left out is the embedding model's own.
#[derive(Debug, Default)]
pub struct RecallConfig {
    pub ranking: Ranking,
    min_relevance_set: bool,
}

impl<'de> Deserialize<'de> for RecallConfig {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let table = toml::Table::deserialize(d)?;
        let min_relevance_set = table.contains_key("min_relevance");
        let ranking = toml::Value::Table(table)
            .try_into()
            .map_err(serde::de::Error::custom)?;
        Ok(Self {
            ranking,
            min_relevance_set,
        })
    }
}

impl Config {
    /// What a companion recalls with: `[recall]`, with the embedding model's
    /// own `min_relevance` unless the file sets one.
    pub fn ranking(&self) -> Ranking {
        let mut ranking = self.recall.ranking.clone();
        if !self.recall.min_relevance_set {
            ranking.min_relevance = self.embedding.model.min_relevance();
        }
        ranking
    }

    /// `[embedding] duplicate_similarity`, or the embedding model's own.
    pub fn duplicate_similarity(&self) -> f32 {
        self.embedding
            .duplicate_similarity
            .unwrap_or(self.embedding.model.duplicate_similarity())
    }

    /// The lore as config.toml sets it up.
    pub fn lore(&self, paths: &Paths) -> clanka_core::Lore {
        let dir = match &self.lore.dir {
            Some(dir) => paths.config.join(dir),
            None => paths.config.join("lore"),
        };
        clanka_core::Lore {
            dir,
            tokens: self.lore.tokens,
        }
    }
}

/// The conversation's allowance, for every companion on this machine. A
/// front end's own setting (`--session-tokens`, the Hermes profile's
/// `session_tokens`) wins over it for one companion.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionConfig {
    /// Estimated tokens of conversation before the companion is too tired to
    /// go on (one per 3 characters). Sleep reads this much of the night.
    #[serde(default = "session_tokens")]
    pub tokens: usize,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            tokens: session_tokens(),
        }
    }
}

fn session_tokens() -> usize {
    clanka_core::SESSION_TOKENS
}

/// The memory budget, for every companion on this machine. A front end's own
/// setting (`--budget`, the Hermes profile's `memory_tokens`) wins over it
/// for one companion.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryConfig {
    /// Estimated tokens the memory context of one turn may use: the persona,
    /// the soul's sections, what the user told, mood, the note, recalled
    /// memories and hot threads.
    #[serde(default = "memory_tokens")]
    pub tokens: usize,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            tokens: memory_tokens(),
        }
    }
}

fn memory_tokens() -> usize {
    clanka_core::MEMORY_TOKENS
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticsConfig {
    /// Whether what clanka does is noted in the local diagnostics log, which
    /// holds numbers and fixed words, never what was said (see
    /// [`crate::diagnostics`]).
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// Where the log is also sent. Unset, it never leaves the machine.
    pub upload: Option<UploadConfig>,
}

impl Default for DiagnosticsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            upload: None,
        }
    }
}

/// An endpoint the diagnostics log is sent to: the owner's own, or one
/// someone they trust runs for them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadConfig {
    /// Takes a POST of one JSON object per line. The token it asks for, if
    /// any, is not here: [`Keys::upload_token`] has it.
    pub url: String,
}

fn enabled() -> bool {
    true
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiConfig {
    /// Which symbols mark the lines clanka prints and its progress row.
    #[serde(default)]
    pub glyphs: crate::ui::GlyphSetting,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmbeddingConfig {
    #[serde(default)]
    pub model: Embedding,
    /// Cosine similarity from which a new memory is refused as a copy of one
    /// already kept. Another model spreads similar texts differently.
    pub duplicate_similarity: Option<f32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeysConfig {
    #[serde(default)]
    pub store: KeyStore,
}

/// Where a new companion's database key is put.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyStore {
    /// The Secret Service (the login keychain on macOS, Windows Credential
    /// Manager on Windows).
    #[default]
    SecretService,
    /// A file only you can read, `keys/<id>.key` beside config.toml, for a
    /// machine with no Secret Service. Whoever can read your files can then
    /// read the database too: the key no longer waits on your login. A key
    /// file others can read is refused: on Unix one looser than mode 0600, on
    /// Windows one that anyone but you, administrators and the system can
    /// read, or that someone else owns.
    File,
}

/// The model that powers the companion: one definition for every role.
/// `clanka chat` talks with it, and the writer, sleep and the doctor call it.
/// Under `clanka mcp` the host does the talking, so this must name the same
/// model the host is set to; clanka can't see or check the host's model.
/// Any OpenAI-compatible chat completions endpoint with tool calls.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelConfig {
    /// Up to and including `/v1`, e.g. `https://api.example.com/v1`.
    pub base_url: String,
    pub model: String,
    /// Environment variable holding the API key.
    #[serde(default = "default_key_env")]
    pub api_key_env: String,
    /// How hard the model thinks before it answers. Unset, the request names
    /// no effort and the endpoint uses the model's own.
    pub effort: Option<Effort>,
}

fn default_key_env() -> String {
    "CLANKA_MODEL_API_KEY".into()
}

/// How hard a model thinks before it answers: the levels of the
/// OpenAI-compatible `reasoning_effort`, which are Hermes's too. A model takes
/// the ones it knows; which those are is between it and its endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    /// No thinking, on a model that can go without.
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }
}

/// `[companions.<id>]`: what one companion sets instead of `[model]`'s, any of
/// it: another model on the same endpoint, or an endpoint of its own.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanionConfig {
    /// An endpoint of its own, up to and including `/v1`. It comes with
    /// `api_key_env`: see [`Config::check`].
    pub base_url: Option<String>,
    pub model: Option<String>,
    /// Environment variable holding the key this companion's requests carry.
    pub api_key_env: Option<String>,
    pub effort: Option<Effort>,
}

impl Config {
    /// config.toml's text as settings, refused when [`Self::check`] refuses it.
    pub fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text)?;
        config.check()?;
        Ok(config)
    }

    /// Refuses a `[companions.<id>]` that names an endpoint without the key
    /// for it, or that has no endpoint to be asked at.
    fn check(&self) -> Result<()> {
        for (id, own) in &self.companions {
            // `[model]`'s key is never sent to an endpoint it wasn't named for.
            if own.base_url.is_some() && own.api_key_env.is_none() {
                bail!(
                    "[companions.{id}] sets base_url without api_key_env; name the environment \
                     variable that holds that endpoint's key"
                );
            }
            if self.model.is_some() {
                continue;
            }
            match (&own.base_url, &own.model) {
                (Some(_), None) => bail!(
                    "[companions.{id}] sets base_url but no model, and there is no [model] to \
                     take one from"
                ),
                (None, _) if own.model.is_some() || own.api_key_env.is_some() => bail!(
                    "[companions.{id}] needs a base_url: there is no [model] to take the \
                     endpoint from"
                ),
                _ => {}
            }
        }
        Ok(())
    }

    /// The model one companion talks and remembers with: `[model]`, with
    /// whatever its own `[companions.<id>]` sets instead. `None` when neither
    /// names an endpoint.
    pub fn model_for(&self, companion: Uuid) -> Option<ModelConfig> {
        let Some(own) = self.companions.get(&companion) else {
            return self.model.clone();
        };
        let shared = self.model.as_ref();
        Some(ModelConfig {
            base_url: (own.base_url.clone()).or_else(|| shared.map(|m| m.base_url.clone()))?,
            model: (own.model.clone()).or_else(|| shared.map(|m| m.model.clone()))?,
            api_key_env: (own.api_key_env.clone())
                .or_else(|| shared.map(|m| m.api_key_env.clone()))?,
            effort: own.effort.or(shared.and_then(|m| m.effort)),
        })
    }

    /// [`Self::model_for`] the companion whose soul.md this is.
    pub fn model_of(&self, soul: &Path) -> Result<Option<ModelConfig>> {
        if self.model.is_none() && self.companions.is_empty() {
            return Ok(None);
        }
        Ok(self.model_for(Soul::load(soul)?.traits.id))
    }

    pub fn load(paths: &Paths) -> Result<Self> {
        let path = paths.config_file();
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text)
                .map_err(|e| clanka_core::Error::ConfigInvalid(format!("{e:#}")))
                .with_context(|| format!("reading {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }
}

/// The Secret Service on Linux; macOS has none, so its login keychain there,
/// and Windows Credential Manager on Windows.
#[cfg(all(unix, not(target_os = "macos")))]
fn os_store() -> keyring_core::Result<std::sync::Arc<keyring_core::CredentialStore>> {
    Ok(zbus_secret_service_keyring_store::Store::new()?)
}

#[cfg(target_os = "macos")]
fn os_store() -> keyring_core::Result<std::sync::Arc<keyring_core::CredentialStore>> {
    Ok(apple_native_keyring_store::keychain::Store::new()?)
}

/// Entries are generic credentials named `<entry>.clanka`.
#[cfg(windows)]
fn os_store() -> keyring_core::Result<std::sync::Arc<keyring_core::CredentialStore>> {
    Ok(windows_native_keyring_store::Store::new()?)
}

/// The OS store `store = "secret-service"` means, as messages name it.
const OS_STORE: &str = if cfg!(windows) {
    "Windows Credential Manager"
} else {
    "Secret Service"
};

/// Where database keys are kept: the Secret Service, or a key file when you
/// chose that in config.toml. A companion's key file wins when it exists,
/// whatever the setting, so a companion moved here with its key still opens.
/// The diagnostics upload token is kept the same way.
pub struct Keys {
    dir: PathBuf,
    store: KeyStore,
}

impl Keys {
    pub fn new(paths: &Paths, config: &Config) -> Self {
        Self {
            dir: paths.config.join("keys"),
            store: config.keys.store,
        }
    }

    fn file(&self, companion: Uuid) -> PathBuf {
        self.dir.join(format!("{companion}.key"))
    }

    fn upload_token_file(&self) -> PathBuf {
        self.dir.join("diagnostics.token")
    }

    fn entry(name: &str) -> Result<keyring_core::Entry> {
        static STORE: std::sync::Once = std::sync::Once::new();
        static FAILED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        STORE.call_once(|| match os_store() {
            Ok(store) => keyring_core::set_default_store(store),
            Err(e) => {
                let _ = FAILED.set(e.to_string());
            }
        });
        if let Some(e) = FAILED.get() {
            bail!("{OS_STORE} unavailable: {e}");
        }
        Ok(keyring_core::Entry::new(KEYRING_SERVICE, name)?)
    }

    /// The secret in `path`, if the file is there. A file others can read is
    /// refused.
    #[cfg(not(windows))]
    fn read_file(path: &Path) -> Result<Option<String>> {
        let key = match std::fs::read_to_string(path) {
            Ok(key) => key,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path)?.permissions().mode();
            if mode & 0o077 != 0 {
                bail!(
                    "{} can be read by other users; run `chmod 600` on it",
                    path.display()
                );
            }
        }
        Ok(Some(key.trim().to_owned()))
    }

    /// The secret in `path`, if the file is there. A file that anyone but you,
    /// administrators and the system can read, or that someone else owns, is
    /// refused. The access list is read from the handle the key is then read
    /// from, so the file checked is the file read.
    #[cfg(windows)]
    fn read_file(path: &Path) -> Result<Option<String>> {
        use std::io::Read;
        let mut file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let security = Security::of(&file)
            .with_context(|| format!("reading who can open {}", path.display()))?;
        let user = current_user_sid()?;
        let reach = reach(
            security.owner.as_deref(),
            security.list.as_deref(),
            &[&user, SYSTEM_SID, ADMINISTRATORS_SID],
        );
        if reach != Reach::Private {
            bail!("{}", refusal(path, &user, &reach));
        }
        let mut key = String::new();
        file.read_to_string(&mut key)
            .with_context(|| format!("reading {}", path.display()))?;
        Ok(Some(key.trim().to_owned()))
    }

    pub fn store(&self, companion: Uuid, key: &str) -> Result<()> {
        match self.store {
            KeyStore::SecretService => Self::entry(&companion.to_string())
                .and_then(|entry| Ok(entry.set_password(key)?))
                .with_context(|| {
                    format!(
                        "storing the database key in the {OS_STORE}; on a machine without one, \
                         put `[keys]` and `store = \"file\"` in config.toml"
                    )
                }),
            KeyStore::File => {
                let path = self.file(companion);
                write_private(&self.dir, &path, key)
                    .with_context(|| format!("writing {}", path.display()))
            }
        }
    }

    /// Drops a key `store` put away, for a companion that was never set up
    /// after all. Best effort: a key left behind opens nothing.
    pub fn forget(&self, companion: Uuid) {
        match self.store {
            KeyStore::SecretService => {
                if let Ok(entry) = Self::entry(&companion.to_string()) {
                    let _ = entry.delete_credential();
                }
            }
            KeyStore::File => {
                let _ = std::fs::remove_file(self.file(companion));
            }
        }
    }

    /// The token sent with the diagnostics log, if `clanka diagnostics token`
    /// put one away. Unlike a database key it is only looked for where the
    /// setting says: no token moves here with a companion.
    pub fn upload_token(&self) -> Result<Option<String>> {
        match self.store {
            KeyStore::SecretService => Self::entry(UPLOAD_TOKEN_ENTRY)
                .and_then(|entry| match entry.get_password() {
                    Ok(token) => Ok(Some(token)),
                    Err(keyring_core::Error::NoEntry) => Ok(None),
                    Err(e) => Err(e.into()),
                })
                .with_context(|| {
                    format!(
                        "reading the diagnostics upload token from the {OS_STORE}; on a \
                         machine without one, put `[keys]` and `store = \"file\"` in config.toml"
                    )
                }),
            KeyStore::File => Self::read_file(&self.upload_token_file()),
        }
    }

    /// Puts the diagnostics upload token away, replacing the one before it.
    pub fn store_upload_token(&self, token: &str) -> Result<()> {
        match self.store {
            KeyStore::SecretService => Self::entry(UPLOAD_TOKEN_ENTRY)
                .and_then(|entry| Ok(entry.set_password(token)?))
                .with_context(|| {
                    format!(
                        "storing the diagnostics upload token in the {OS_STORE}; on a \
                         machine without one, put `[keys]` and `store = \"file\"` in config.toml"
                    )
                }),
            KeyStore::File => {
                let path = self.upload_token_file();
                write_private(&self.dir, &path, token)
                    .with_context(|| format!("writing {}", path.display()))
            }
        }
    }

    /// Drops the diagnostics upload token, and says whether there was one.
    pub fn forget_upload_token(&self) -> Result<bool> {
        match self.store {
            KeyStore::SecretService => Self::entry(UPLOAD_TOKEN_ENTRY)
                .and_then(|entry| match entry.delete_credential() {
                    Ok(()) => Ok(true),
                    Err(keyring_core::Error::NoEntry) => Ok(false),
                    Err(e) => Err(e.into()),
                })
                .with_context(|| {
                    format!("dropping the diagnostics upload token from the {OS_STORE}")
                }),
            KeyStore::File => {
                let path = self.upload_token_file();
                match std::fs::remove_file(&path) {
                    Ok(()) => Ok(true),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                    Err(e) => Err(e).with_context(|| format!("removing {}", path.display())),
                }
            }
        }
    }

    /// Where the diagnostics upload token is kept, for telling its owner.
    pub fn upload_token_place(&self) -> String {
        match self.store {
            KeyStore::SecretService if cfg!(target_os = "macos") => "the login keychain".to_owned(),
            KeyStore::SecretService => format!("the {OS_STORE}"),
            KeyStore::File => self.upload_token_file().display().to_string(),
        }
    }
}

/// Writes a file only its owner can read, in a directory only they can enter.
/// Replaces an existing file. On Windows the file gets an access list of its
/// own (see [`create_new_private`]); the directory keeps the one it inherits,
/// which shows the files' names but not their content.
pub fn write_private(dir: &Path, path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut dir_options = std::fs::DirBuilder::new();
    dir_options.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir_options.mode(0o700);
    }
    dir_options.create(dir)?;
    // Written whole and renamed: a key is never half there. The rename keeps
    // the file's permissions, on Windows its own access list too.
    let partial = path.with_extension("part");
    let _ = std::fs::remove_file(&partial);
    let mut file = create_new_private(&partial)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&partial, path)
}

/// Creates `path`, which must not exist yet, for writing, with mode 0600.
#[cfg(not(windows))]
fn create_new_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Creates `path`, which must not exist yet, for writing, with an access list
/// of its own: full control for the current user, administrators and the
/// system, and nothing inherited from the directory. The list is set in the
/// call that creates the file, because a handle opened on the empty file
/// before a later change would keep its access and read what is written.
///
/// The path goes to `CreateFileW` as it is, without the `\\?\` prefix std
/// adds for long paths, so a path over 260 characters fails here, loudly and
/// with nothing written. Key paths that long need a `CLANKA_HOME` of about
/// 200 characters; this is a known limit, not an oversight.
#[cfg(windows)]
fn create_new_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, RawHandle};
    use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::{
        CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE,
    };

    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    // P: protected, so nothing is inherited; FA: full access.
    let sddl = format!(
        "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{})",
        current_user_sid()?
    );
    let sddl = wide(sddl.as_ref());
    let path = wide(path.as_os_str());
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `sddl` is a NUL-terminated UTF-16 string that outlives the
    // call, and `descriptor` is a valid place for the result.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: `path` is NUL-terminated UTF-16, `attributes` points at the
    // descriptor converted above, which is still allocated, and the template
    // handle may be null. The sharing is what std's `OpenOptions` asks for.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    let created = if handle == INVALID_HANDLE_VALUE {
        Err(std::io::Error::last_os_error())
    } else {
        // SAFETY: `handle` was just opened and nothing else owns it.
        Ok(unsafe { std::fs::File::from_raw_handle(handle as RawHandle) })
    };
    // SAFETY: the system allocated `descriptor` with LocalAlloc, and the file
    // holds a copy of it, so it is freed once and not used again.
    unsafe { LocalFree(descriptor) };
    created
}

/// The current user's security identifier, as in `S-1-5-21-…`.
#[cfg(windows)]
fn current_user_sid() -> std::io::Result<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo-handle of the current process needs no closing, and
    // `token` is a valid place for the new handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let sid = (|| {
        let mut len = 0u32;
        // SAFETY: a null buffer of length 0 asks only for the length needed;
        // the call fails, as expected, and sets `len`.
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len) };
        // u64s, so the buffer is aligned for TOKEN_USER and the pointers in it.
        let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
        // SAFETY: `buffer` holds at least `len` bytes and is aligned for
        // TOKEN_USER.
        let ok = unsafe {
            GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), len, &mut len)
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the call above wrote a TOKEN_USER at the start of `buffer`,
        // whose SID points into `buffer`, which is alive until this returns.
        let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
        // SAFETY: `user.User.Sid` points into `buffer`, still alive here.
        unsafe { sid_text(user.User.Sid) }
    })();
    // SAFETY: `token` was opened above and is closed once.
    unsafe { CloseHandle(token) };
    sid
}

/// `sid` as text, as in `S-1-5-18`.
///
/// # Safety
/// `sid` must point at a valid SID.
#[cfg(windows)]
unsafe fn sid_text(sid: windows_sys::Win32::Security::PSID) -> std::io::Result<String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    let mut text: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: the caller vouches for `sid`, and `text` is a valid place for
    // the string the system allocates.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `text` is a NUL-terminated UTF-16 string from the system; it is
    // read up to the NUL, then freed with LocalFree once.
    Ok(unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        sid
    })
}

#[cfg(windows)]
const SYSTEM_SID: &str = "S-1-5-18";
#[cfg(windows)]
const ADMINISTRATORS_SID: &str = "S-1-5-32-544";

/// One entry of a file's access list, as far as deciding who can read the
/// file needs it.
#[cfg(windows)]
#[derive(Debug, Clone, PartialEq)]
enum AccessEntry {
    /// Lets the identity in, whatever rights it grants.
    Allow(String),
    /// Only takes access away.
    Deny,
    /// Passed on to what a folder holds; does not apply to the file itself.
    InheritOnly,
    /// A kind of entry this code does not read (its type number), such as one
    /// with a condition. It may let someone in, so it counts against the file.
    Unknown(u8),
}

/// Who besides the allowed identities can reach a key file.
#[cfg(windows)]
#[derive(Debug, PartialEq)]
enum Reach {
    Private,
    /// The file has no access list, which lets everyone in.
    NoList,
    Others(Vec<Other>),
}

#[cfg(windows)]
#[derive(Debug, PartialEq)]
enum Other {
    /// The file's owner, who can always rewrite its access list; `None` when
    /// it has none.
    Owner(Option<String>),
    Allowed(String),
    Unknown(u8),
}

/// Who besides `allowed` can reach a file with this owner and access list,
/// comparing identifiers only. Entries that deny or apply only to what a
/// folder holds are skipped; inherited entries count like any other.
#[cfg(windows)]
fn reach(owner: Option<&str>, list: Option<&[AccessEntry]>, allowed: &[&str]) -> Reach {
    let Some(list) = list else {
        return Reach::NoList;
    };
    let mut others = Vec::new();
    if !owner.is_some_and(|owner| allowed.contains(&owner)) {
        others.push(Other::Owner(owner.map(str::to_owned)));
    }
    for entry in list {
        let other = match entry {
            AccessEntry::Allow(sid) if !allowed.contains(&sid.as_str()) => {
                Other::Allowed(sid.clone())
            }
            AccessEntry::Unknown(kind) => Other::Unknown(*kind),
            AccessEntry::Allow(_) | AccessEntry::Deny | AccessEntry::InheritOnly => continue,
        };
        if !others.contains(&other) {
            others.push(other);
        }
    }
    if others.is_empty() {
        Reach::Private
    } else {
        Reach::Others(others)
    }
}

/// Why a key file is refused, and the commands that make it private: each
/// one on a line of its own, to run in that order. `/reset` drops every
/// entry the file has of its own, including kinds `/remove` cannot name;
/// then the second command leaves exactly the three. They run as printed in
/// `cmd`, and in Windows PowerShell and PowerShell 7 too unless the path holds
/// something those expand inside double quotes: under a folder named
/// `a$HOME b` both PowerShells read `$HOME` as a variable and icacls finds no
/// such file. No quoting is right in all three shells.
#[cfg(windows)]
fn refusal(path: &Path, user: &str, reach: &Reach) -> String {
    let file = path.display();
    let mut commands = Vec::new();
    let why = match reach {
        Reach::Private => unreachable!("a private file is not refused"),
        Reach::NoList => format!(
            "{file} has no access list, so anyone can read it. A drive without permissions, \
             such as FAT or exFAT, cannot keep a key file private: keep clanka's files on an \
             NTFS drive. On NTFS, to make it yours alone, run:"
        ),
        Reach::Others(others) => {
            let who: Vec<String> = others
                .iter()
                .map(|other| match other {
                    Other::Owner(Some(sid)) => format!("its owner, {}", account(sid)),
                    Other::Owner(None) => "anyone, as it has no owner".to_owned(),
                    Other::Allowed(sid) => account(sid),
                    Other::Unknown(kind) => {
                        format!(
                            "whoever an entry of a kind clanka cannot read lets in (type {kind})"
                        )
                    }
                })
                .collect();
            if others.iter().any(|other| matches!(other, Other::Owner(_))) {
                commands.push(format!("icacls \"{file}\" /setowner *{user}"));
            }
            format!(
                "{file} can be read by others than you, administrators and the system: {}. \
                 To make it yours alone, run in order:",
                who.join("; ")
            )
        }
    };
    commands.push(format!("icacls \"{file}\" /reset"));
    commands.push(format!(
        "icacls \"{file}\" /inheritance:r /grant:r *{SYSTEM_SID}:F *{ADMINISTRATORS_SID}:F *{user}:F"
    ));
    format!("{why}\n  {}", commands.join("\n  "))
}

/// An identity as people know it, `JFA-WINDOWS\jfalava (S-1-5-21-…)`, or
/// its identifier alone when it has no name here.
#[cfg(windows)]
fn account(sid: &str) -> String {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
    use windows_sys::Win32::Security::{LookupAccountSidW, PSID};
    let text: Vec<u16> = sid.encode_utf16().chain([0]).collect();
    let mut psid: PSID = std::ptr::null_mut();
    // SAFETY: `text` is NUL-terminated UTF-16 and `psid` a valid place for the
    // SID the system allocates.
    if unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut psid) } == 0 {
        return sid.to_owned();
    }
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut name_len, mut domain_len, mut kind) = (256u32, 256u32, 0);
    // SAFETY: both buffers hold the lengths passed with them, and `psid` is
    // the valid SID converted above.
    let found = unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            psid,
            name.as_mut_ptr(),
            &mut name_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut kind,
        )
    } != 0;
    // SAFETY: the system allocated `psid` with LocalAlloc; it is freed once.
    unsafe { LocalFree(psid) };
    if !found {
        return sid.to_owned();
    }
    let name = String::from_utf16_lossy(&name[..name_len as usize]);
    match String::from_utf16_lossy(&domain[..domain_len as usize]) {
        domain if domain.is_empty() => format!("{name} ({sid})"),
        domain => format!("{domain}\\{name} ({sid})"),
    }
}

/// A file's owner and access list, read from an open handle to it.
#[cfg(windows)]
struct Security {
    owner: Option<String>,
    /// `None` when the file has no access list.
    list: Option<Vec<AccessEntry>>,
}

#[cfg(windows)]
impl Security {
    fn of(file: &std::fs::File) -> std::io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
        use windows_sys::Win32::Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce,
            INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
        };
        use windows_sys::Win32::System::SystemServices::{
            ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE,
        };

        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: the handle is the open file's, and every out pointer is a
        // valid place for what the system writes. `owner` and `dacl` point
        // into `descriptor`, which is freed below after they are read.
        let status = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if status != 0 {
            return Err(std::io::Error::from_raw_os_error(status as i32));
        }
        let read = || -> std::io::Result<Self> {
            let owner = if owner.is_null() {
                None
            } else {
                // SAFETY: a non-null owner from the call above is a valid SID.
                Some(unsafe { sid_text(owner)? })
            };
            if dacl.is_null() {
                return Ok(Self { owner, list: None });
            }
            // SAFETY: a non-null `dacl` from the call above is a valid ACL.
            let count = unsafe { (*dacl).AceCount };
            let mut list = Vec::with_capacity(count.into());
            for index in 0..u32::from(count) {
                let mut ace: *mut std::ffi::c_void = std::ptr::null_mut();
                // SAFETY: `index` is below the list's count of entries.
                if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
                    return Err(std::io::Error::last_os_error());
                }
                // SAFETY: every entry starts with an ACE_HEADER.
                let header = unsafe { &*ace.cast::<ACE_HEADER>() };
                let entry = if u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0 {
                    AccessEntry::InheritOnly
                } else if u32::from(header.AceType) == ACCESS_ALLOWED_ACE_TYPE {
                    // SAFETY: an entry of this type is an ACCESS_ALLOWED_ACE,
                    // whose SID starts at `SidStart`.
                    let sid = unsafe { &raw mut (*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart };
                    // SAFETY: that is a valid SID inside the entry.
                    AccessEntry::Allow(unsafe { sid_text(sid.cast())? })
                } else if u32::from(header.AceType) == ACCESS_DENIED_ACE_TYPE {
                    AccessEntry::Deny
                } else {
                    AccessEntry::Unknown(header.AceType)
                };
                list.push(entry);
            }
            Ok(Self {
                owner,
                list: Some(list),
            })
        };
        let security = read();
        // SAFETY: the system allocated `descriptor` with LocalAlloc; nothing
        // read from it is used after this.
        unsafe { LocalFree(descriptor) };
        security
    }
}

impl KeySource for Keys {
    fn key(&self, companion: Uuid) -> clanka_core::Result<String> {
        let err = |e: String| clanka_core::Error::Key(e);
        if let Some(key) =
            Self::read_file(&self.file(companion)).map_err(|e| err(format!("{e:#}")))?
        {
            return Ok(key);
        }
        Self::entry(&companion.to_string())
            .and_then(|entry| Ok(entry.get_password()?))
            .map_err(|e| {
                err(format!(
                    "no key for {companion} in the {OS_STORE} ({e:#}) or in {}",
                    self.file(companion).display()
                ))
            })
    }
}

pub struct OsRng;

impl Rng for OsRng {
    fn next_seed(&self) -> u64 {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).expect("the OS has no randomness");
        u64::from_le_bytes(bytes)
    }
}

/// Random bytes as lowercase hex, `bytes * 2` characters long.
pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("the OS has no randomness");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a file's contents, as lowercase hex.
pub fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buf)
            .with_context(|| format!("reading {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// One loaded embedding model shared by several handles, so two handles to
/// the same companion don't load it twice.
#[derive(Clone)]
pub struct SharedEmbedder(Arc<FastEmbedder>);

impl SharedEmbedder {
    /// Loads the embedding model config.toml names.
    pub fn load(paths: &Paths) -> Result<Self> {
        Self::of(paths, Config::load(paths)?.embedding.model)
    }

    /// Loads `embedding` from the models directory.
    pub fn of(paths: &Paths, embedding: Embedding) -> Result<Self> {
        let dir = embedding.dir(paths);
        // Every file, not only the model: an interrupted download leaves some.
        if let Some((missing, ..)) = embedding
            .files()
            .iter()
            .find(|(local, ..)| !dir.join(local).exists())
        {
            bail!(
                "embedding model file {} is missing; run `clanka embedding`",
                dir.join(missing).display()
            );
        }
        Ok(Self(Arc::new(FastEmbedder::from_dir(
            embedding.model(),
            embedding.id(),
            &dir,
        )?)))
    }
}

impl Embedder for SharedEmbedder {
    fn model_id(&self) -> &str {
        self.0.model_id()
    }
    fn dimensions(&self) -> usize {
        self.0.dimensions()
    }
    fn embed(&self, texts: &[&str]) -> clanka_core::Result<Vec<Vec<f32>>> {
        self.0.embed(texts)
    }
}

/// Opens a companion backed by its model. Without one, the writer, sleep and
/// the doctor fail with a message saying how to set it.
pub fn open(
    paths: &Paths,
    soul: &Path,
    embedder: SharedEmbedder,
    model: Option<&ModelConfig>,
) -> Result<Companion> {
    open_with(paths, soul, embedder, llm(model))
}

/// The companion's model as config.toml sets it, or one that says how to.
pub fn llm(model: Option<&ModelConfig>) -> Box<dyn Llm> {
    match model {
        Some(m) => Box::new(OpenAiModel::new(m.clone())),
        None => Box::new(NoModel),
    }
}

/// Opens a companion on a model the host supplies, e.g. a plugin's handle on
/// the host's own active model.
pub fn open_with(
    paths: &Paths,
    soul: &Path,
    embedder: impl Embedder + 'static,
    llm: Box<dyn Llm>,
) -> Result<Companion> {
    open_as(paths, soul, embedder, llm, false)
}

/// [`open_with`] for a front end about to talk with the companion: one whose
/// persona changed since its memories were written, or whose lore has an
/// error in what it reads, is refused, and the refusal is noted as the open's
/// error.
pub fn open_to_talk(
    paths: &Paths,
    soul: &Path,
    embedder: impl Embedder + 'static,
    llm: Box<dyn Llm>,
) -> Result<Companion> {
    open_as(paths, soul, embedder, llm, true)
}

fn open_as(
    paths: &Paths,
    soul: &Path,
    embedder: impl Embedder + 'static,
    llm: Box<dyn Llm>,
    to_talk: bool,
) -> Result<Companion> {
    let config = Config::load(paths)?;
    let deps = deps(paths, &config, embedder, llm)?;
    let started = std::time::Instant::now();
    let opened = Companion::open(&paths.data, soul, deps).and_then(|mut companion| {
        companion.set_lore(Some(config.lore(paths)));
        if !to_talk {
            return Ok(companion);
        }
        if let PersonaStatus::Changed { .. } = companion.persona_status() {
            return Err(clanka_core::Error::PersonaUnresolved);
        }
        // Lore it would read wrong is refused like a persona not settled.
        let problems = companion.lore_problems()?;
        if !problems.is_empty() {
            return Err(clanka_core::Error::LoreInvalid(problems));
        }
        Ok(companion)
    });
    Log::open(paths, &config).record(
        match &opened {
            Ok(companion) => Some(companion.id()),
            Err(_) => companion_id(soul),
        },
        &Event::Open {
            ms: ms_since(started),
            created: opened
                .as_ref()
                .is_ok_and(|companion| *companion.persona_status() == PersonaStatus::New),
            error: opened.as_ref().err().map(clanka_core::Error::code),
        },
    );
    let mut companion = opened?;
    // Plain messages, not core errors: a bad setting isn't a broken companion.
    let config_file = paths.config_file();
    let bad = |e: clanka_core::Error| anyhow::anyhow!("{}: {e}", config_file.display());
    companion.set_ranking(config.ranking()).map_err(bad)?;
    companion
        .set_session_tokens(config.session.tokens)
        .map_err(bad)?;
    companion
        .set_memory_tokens(config.memory.tokens)
        .map_err(bad)?;
    if config.lore.tokens == 0 {
        return Err(bad(clanka_core::Error::Invalid(
            "[lore] tokens is 0; lore needs some room".into(),
        )));
    }
    companion
        .set_duplicate_similarity(config.duplicate_similarity())
        .map_err(bad)?;
    Ok(companion)
}

/// Whose soul.md this is, for an event about a companion that is not open:
/// the ID in the file, or the one it is named after (`clanka init` writes
/// `<id>.md`) when the file is gone or is no soul.
pub fn companion_id(soul: &Path) -> Option<Uuid> {
    let named = || soul.file_stem()?.to_str()?.parse().ok();
    Soul::load(soul).map_or_else(|_| named(), |soul| Some(soul.traits.id))
}

/// The doctor's re-embed: opens a companion whose vectors came from another
/// embedding model and rebuilds every one with `embedder`. `progress` hears how
/// many memories are embedded, of how many, and answers whether to go on.
pub fn reembed(
    paths: &Paths,
    soul: &Path,
    embedder: SharedEmbedder,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Companion> {
    let deps = deps(paths, &Config::load(paths)?, embedder, Box::new(NoModel))?;
    Ok(Companion::reembed(&paths.data, soul, deps, progress)?)
}

fn deps(
    paths: &Paths,
    config: &Config,
    embedder: impl Embedder + 'static,
    llm: Box<dyn Llm>,
) -> Result<Deps> {
    std::fs::create_dir_all(&paths.data)?;
    Ok(Deps {
        llm,
        embedder: Box::new(embedder),
        clock: Box::new(SystemClock),
        rng: Box::new(OsRng),
        keys: Box::new(Keys::new(paths, config)),
        diagnostics: Box::new(Log::open(paths, config)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(root: &Path) -> Paths {
        Paths {
            config: root.join("config"),
            souls: root.join("config/souls"),
            data: root.join("data"),
            models: root.join("data/models"),
        }
    }

    #[test]
    fn clanka_home_holds_everything_unless_it_is_empty() {
        let home = Path::new("somewhere").join("clanka");
        let set = Paths::under(Some(home.clone().into())).unwrap();
        assert_eq!(set.config, home.join("config"));
        assert_eq!(set.souls, home.join("config").join("souls"));
        assert_eq!(set.data, home.join("data"));
        assert_eq!(set.models, home.join("data").join("models"));

        let dirs = directories::ProjectDirs::from("", "", "clanka").unwrap();
        for unset in [None, Some("".into())] {
            let paths = Paths::under(unset).unwrap();
            // Linux and macOS keep the files where they always were.
            #[cfg(not(windows))]
            {
                assert_eq!(paths.config, dirs.config_dir());
                assert_eq!(paths.data, dirs.data_dir());
            }
            // Windows keeps them out of the roaming profile.
            #[cfg(windows)]
            {
                assert_ne!(paths.config, dirs.config_dir());
                assert_ne!(paths.data, dirs.data_dir());
            }
        }
    }

    #[test]
    fn config_reads_the_optional_sections() {
        let config: Config = toml::from_str(
            "[embedding]\nmodel = \"multilingual\"\nduplicate_similarity = 0.9\n\
             [recall]\nlimit = 3\n\
             [keys]\nstore = \"file\"\n\
             [ui]\nglyphs = \"unicode\"\n",
        )
        .unwrap();
        assert_eq!(config.embedding.model, Embedding::Multilingual);
        assert_eq!(config.embedding.duplicate_similarity, Some(0.9));
        assert_eq!(config.ranking().limit, 3);
        // A field the file leaves out keeps its default.
        assert_eq!(
            config.ranking().seared_limit,
            Ranking::default().seared_limit
        );
        assert_eq!(config.keys.store, KeyStore::File);
        assert_eq!(config.ui.glyphs, crate::ui::GlyphSetting::Unicode);
        assert!(config.diagnostics.enabled);
        assert!(config.diagnostics.upload.is_none());
        assert_eq!(config.session.tokens, clanka_core::SESSION_TOKENS);
        let long: Config = toml::from_str("[session]\ntokens = 128000\n").unwrap();
        assert_eq!(long.session.tokens, 128_000);
        assert_eq!(config.memory.tokens, clanka_core::MEMORY_TOKENS);
        let more: Config = toml::from_str("[memory]\ntokens = 40000\n").unwrap();
        assert_eq!(more.memory.tokens, 40_000);
        let upload = "[diagnostics.upload]\nurl = \"https://example.com/v1/events\"\n";
        let sending: Config = toml::from_str(upload).unwrap();
        let url = sending.diagnostics.upload.unwrap().url;
        assert_eq!(url, "https://example.com/v1/events");
        assert!(sending.diagnostics.enabled);
        // The token is kept with the keys, never in the file.
        assert!(toml::from_str::<Config>(&format!("{upload}token = \"t\"\n")).is_err());

        let empty: Config = toml::from_str("").unwrap();
        assert_eq!(empty.embedding.model, Embedding::English);
        assert_eq!(empty.snapshots.keep, 3);
        let none: Config = toml::from_str("[snapshots]\nkeep = 0\n").unwrap();
        assert_eq!(none.snapshots.keep, 0);
        assert_eq!(empty.keys.store, KeyStore::SecretService);
        assert_eq!(empty.ui.glyphs, crate::ui::GlyphSetting::Auto);
        assert!(toml::from_str::<Config>("[ui]\nglyphs = \"emoji\"\n").is_err());
        // A misspelt setting is an error, not silently ignored.
        assert!(toml::from_str::<Config>("[recall]\nlimits = 3\n").is_err());

        // The thresholds a file leaves out are the model's own; one it sets,
        // even to the English model's value, is kept.
        let nomic: Config = toml::from_str("[embedding]\nmodel = \"nomic\"\n").unwrap();
        assert_eq!(nomic.ranking().min_relevance, 0.6);
        assert_eq!(nomic.duplicate_similarity(), NOMIC_DUPLICATE_SIMILARITY);
        assert_eq!(empty.ranking().min_relevance, 0.25);
        assert_eq!(empty.duplicate_similarity(), 0.92);
        let set: Config = toml::from_str(
            "[embedding]\nmodel = \"nomic\"\nduplicate_similarity = 0.92\n\
             [recall]\nmin_relevance = 0.25\n",
        )
        .unwrap();
        assert_eq!(set.ranking().min_relevance, 0.25);
        assert_eq!(set.duplicate_similarity(), 0.92);
    }

    #[test]
    fn a_companion_sets_its_own_model_and_effort_over_the_shared_one() {
        let named = Uuid::from_u128(1);
        let thinker = Uuid::from_u128(2);
        let elsewhere = Uuid::from_u128(3);
        let model = "[model]\nbase_url = \"https://api.example.com/v1\"\nmodel = \"shared\"\n\
                     api_key_env = \"A_KEY\"\neffort = \"low\"\n";
        let own = format!(
            "[companions.{named}]\nmodel = \"its-own\"\n\
             [companions.{thinker}]\neffort = \"high\"\n"
        );
        let other = format!(
            "[companions.{elsewhere}]\nbase_url = \"https://other.example.com/v1\"\n\
             model = \"theirs\"\napi_key_env = \"OTHER_KEY\"\n"
        );
        let config = Config::parse(&format!("{model}{own}{other}")).unwrap();
        let of = |id| {
            let m = config.model_for(id).unwrap();
            (m.base_url, m.api_key_env, m.model, m.effort)
        };
        let shared = |name: &str, effort| {
            let url = "https://api.example.com/v1".to_owned();
            (url, "A_KEY".to_owned(), name.to_owned(), Some(effort))
        };
        // Each keeps what it doesn't set, the endpoint and its key included.
        assert_eq!(of(named), shared("its-own", Effort::Low));
        assert_eq!(of(thinker), shared("shared", Effort::High));
        assert_eq!(of(Uuid::from_u128(4)), shared("shared", Effort::Low));
        // An endpoint of its own is asked with its own key, never [model]'s.
        let theirs = (
            "https://other.example.com/v1".to_owned(),
            "OTHER_KEY".to_owned(),
        );
        assert_eq!(
            of(elsewhere),
            (
                theirs.0.clone(),
                theirs.1.clone(),
                "theirs".to_owned(),
                Some(Effort::Low)
            )
        );

        // Without a [model], a companion with a whole endpoint still has one,
        // and the others have none.
        let alone = Config::parse(&other).unwrap();
        assert_eq!(
            alone
                .model_for(elsewhere)
                .map(|m| (m.base_url, m.api_key_env, m.model, m.effort)),
            Some((theirs.0, theirs.1, "theirs".to_owned(), None))
        );
        assert!(alone.model_for(named).is_none());

        let url = "base_url = \"https://other.example.com/v1\"\n";
        for (bad, why) in [
            // [model]'s key would go to an endpoint it wasn't named for.
            (format!("{model}[companions.{named}]\n{url}"), "api_key_env"),
            // No endpoint to ask its model at.
            (own.clone(), "needs a base_url"),
            (
                format!("[companions.{named}]\n{url}api_key_env = \"K\"\n"),
                "no model",
            ),
        ] {
            let error = Config::parse(&bad).unwrap_err().to_string();
            assert!(error.contains(why), "{bad}: {error}");
        }
        // An effort nobody takes, a companion that is no id and a misspelt
        // setting are errors, not silently ignored.
        for bad in [
            format!("{model}[companions.{named}]\neffort = \"hgih\"\n"),
            format!("{model}[companions.nova]\nmodel = \"its-own\"\n"),
            format!("{model}[companions.{named}]\nmodle = \"its-own\"\n"),
        ] {
            assert!(Config::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_key_file_is_written_wins_over_the_setting_and_is_replaced() {
        let root = tempfile::tempdir().unwrap();
        let paths = paths(root.path());
        let config: Config = toml::from_str("[keys]\nstore = \"file\"\n").unwrap();
        let keys = Keys::new(&paths, &config);
        let id = Uuid::from_u128(7);

        keys.store(id, "abc123").unwrap();
        assert!(
            paths
                .config
                .join("keys")
                .join(format!("{id}.key"))
                .is_file()
        );
        assert_eq!(keys.key(id).unwrap(), "abc123");

        // The file wins whatever config.toml says, so the OS store is never asked.
        let keyring = Keys::new(&paths, &Config::default());
        assert_eq!(keyring.key(id).unwrap(), "abc123");

        // Storing again replaces the key.
        keys.store(id, "def456").unwrap();
        assert_eq!(keys.key(id).unwrap(), "def456");
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_is_private_and_refused_once_others_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let paths = paths(root.path());
        let config: Config = toml::from_str("[keys]\nstore = \"file\"\n").unwrap();
        let keys = Keys::new(&paths, &config);
        let id = Uuid::from_u128(7);

        keys.store(id, "abc123").unwrap();
        let file = paths.config.join(format!("keys/{id}.key"));
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let err = keys.key(id).unwrap_err().to_string();
        assert!(err.contains("chmod 600"), "{err}");
    }

    /// The access list of `file` as `icacls /save` writes it, in a form that
    /// does not depend on the system's language: its flags (`P` when nothing
    /// is inherited, `AI` and the like) and its entries, such as
    /// `A;ID;FA;;;SY`. Read by another means than the code that set them.
    #[cfg(windows)]
    fn access_list(file: &Path) -> (String, Vec<String>) {
        let out = file.with_extension("acl");
        let status = std::process::Command::new("icacls")
            .arg(file)
            .arg("/save")
            .arg(&out)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let bytes = std::fs::read(&out).unwrap();
        std::fs::remove_file(&out).unwrap();
        let utf16: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        let saved = String::from_utf16(&utf16).unwrap();
        let dacl = saved.lines().nth(1).unwrap().trim().to_owned();
        let (flags, list) = dacl
            .strip_prefix("D:")
            .and_then(|dacl| dacl.split_once('('))
            .unwrap_or_else(|| panic!("{saved}"));
        let mut entries: Vec<String> = format!("({list}")
            .split('(')
            .skip(1)
            .map(|entry| entry.trim_end_matches(')').to_owned())
            .collect();
        entries.sort();
        (flags.to_owned(), entries)
    }

    #[cfg(windows)]
    #[test]
    fn a_key_file_is_readable_by_its_user_administrators_and_the_system_only() {
        let output = std::process::Command::new("whoami")
            .args(["/user", "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        let line = String::from_utf8(output.stdout).unwrap();
        let sid = line.trim().rsplit(',').next().unwrap().trim_matches('"');
        assert!(sid.starts_with("S-1-"), "{line}");
        // The list text names this machine's built-in Administrator and Guest
        // accounts by alias, as on a CI runner, which runs as the former.
        let user = match sid.rsplit('-').next() {
            Some("500") => "LA",
            Some("501") => "LG",
            _ => sid,
        };
        let mut own = vec![
            "A;;FA;;;BA".to_owned(),
            "A;;FA;;;SY".to_owned(),
            format!("A;;FA;;;{user}"),
        ];
        own.sort();

        let root = tempfile::tempdir().unwrap();
        let paths = paths(root.path());
        let config: Config = toml::from_str("[keys]\nstore = \"file\"\n").unwrap();
        let keys = Keys::new(&paths, &config);
        let id = Uuid::from_u128(7);
        let file = paths.config.join("keys").join(format!("{id}.key"));

        // The control: a file written plainly beside it has an unprotected
        // list, which takes what its folder passes on (here nothing may be
        // passed on, and it gets the process's default list instead).
        let plain = paths.config.join("keys").join("plain.txt");
        keys.store(id, "abc123").unwrap();
        std::fs::write(&plain, "x").unwrap();
        let (flags, entries) = access_list(&plain);
        assert!(!flags.contains('P'), "{flags} {entries:?}");

        // Protected, so nothing is inherited now or later, and exactly the three.
        let protected = |file: &Path| {
            let (flags, entries) = access_list(file);
            assert!(flags.contains('P'), "{flags} {entries:?}");
            entries
        };
        assert_eq!(protected(&file), own);
        // Replacing it keeps an access list of its own.
        keys.store(id, "def456").unwrap();
        assert_eq!(protected(&file), own);
        assert_eq!(keys.key(id).unwrap(), "def456");
    }

    #[cfg(windows)]
    #[test]
    fn a_key_file_others_can_read_is_refused_until_the_printed_commands_run() {
        let root = tempfile::tempdir().unwrap();
        let paths = paths(&root.path().join("my companions"));
        let config: Config = toml::from_str("[keys]\nstore = \"file\"\n").unwrap();
        let keys = Keys::new(&paths, &config);
        let id = Uuid::from_u128(7);
        keys.store(id, "abc123").unwrap();
        assert_eq!(keys.key(id).unwrap(), "abc123");

        let file = paths.config.join("keys").join(format!("{id}.key"));
        let status = std::process::Command::new("icacls")
            .arg(&file)
            .args(["/grant", "*S-1-1-0:R"])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let err = format!("{:#}", keys.key(id).unwrap_err());
        assert!(err.contains("(S-1-1-0)"), "{err}");
        assert!(err.contains("my companions"), "{err}");

        // The commands, run exactly as printed, one line each, in cmd.
        let commands: Vec<&str> = err
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("icacls "))
            .collect();
        assert_eq!(commands.len(), 2, "{err}");
        for command in commands {
            use std::os::windows::process::CommandExt;
            let status = std::process::Command::new("cmd")
                .raw_arg(format!("/S /C \"{command}\""))
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "{command}");
        }
        assert_eq!(keys.key(id).unwrap(), "abc123");
    }

    #[cfg(windows)]
    #[test]
    fn only_the_user_administrators_and_the_system_may_reach_a_key_file() {
        use AccessEntry::*;
        const USER: &str = "S-1-5-21-1-2-3-1000";
        let allowed = [USER, SYSTEM_SID, ADMINISTRATORS_SID];
        let allow = |sid: &str| Allow(sid.to_owned());
        let three = [allow(SYSTEM_SID), allow(ADMINISTRATORS_SID), allow(USER)];
        let check =
            |owner: Option<&str>, list: Option<&[AccessEntry]>| reach(owner, list, &allowed);

        assert_eq!(check(Some(USER), Some(&three)), Reach::Private);
        // Administrators may own it: they can read it anyway.
        assert_eq!(
            check(Some(ADMINISTRATORS_SID), Some(&three)),
            Reach::Private
        );
        // An empty list lets nobody in.
        assert_eq!(check(Some(USER), Some(&[])), Reach::Private);
        // A deny entry, or one that applies only to what a folder holds,
        // lets nobody in either.
        let mut list = three.to_vec();
        list.extend([Deny, InheritOnly]);
        assert_eq!(check(Some(USER), Some(&list)), Reach::Private);

        // Anyone else let in, by any right, once each.
        let mut list = three.to_vec();
        list.extend([allow("S-1-1-0"), allow("S-1-5-32-545"), allow("S-1-1-0")]);
        assert_eq!(
            check(Some(USER), Some(&list)),
            Reach::Others(vec![
                Other::Allowed("S-1-1-0".into()),
                Other::Allowed("S-1-5-32-545".into())
            ])
        );
        // An entry of a kind not read here may let someone in.
        let mut list = three.to_vec();
        list.push(Unknown(9));
        assert_eq!(
            check(Some(USER), Some(&list)),
            Reach::Others(vec![Other::Unknown(9)])
        );
        // Whoever owns the file can rewrite its list.
        assert_eq!(
            check(Some("S-1-5-21-1-2-3-1001"), Some(&three)),
            Reach::Others(vec![Other::Owner(Some("S-1-5-21-1-2-3-1001".into()))])
        );
        assert_eq!(
            check(None, Some(&three)),
            Reach::Others(vec![Other::Owner(None)])
        );
        // No list at all lets everyone in.
        assert_eq!(check(Some(USER), None), Reach::NoList);
    }

    #[test]
    fn the_upload_token_is_kept_with_the_keys() {
        let root = tempfile::tempdir().unwrap();
        let paths = paths(root.path());
        let config: Config = toml::from_str("[keys]\nstore = \"file\"\n").unwrap();
        let keys = Keys::new(&paths, &config);
        assert_eq!(keys.upload_token().unwrap(), None);
        assert!(!keys.forget_upload_token().unwrap());

        keys.store_upload_token("t0ken").unwrap();
        let file = paths.config.join("keys").join("diagnostics.token");
        assert_eq!(keys.upload_token_place(), file.display().to_string());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(keys.upload_token().unwrap().as_deref(), Some("t0ken"));
        keys.store_upload_token("an0ther").unwrap();
        assert_eq!(keys.upload_token().unwrap().as_deref(), Some("an0ther"));

        assert!(keys.forget_upload_token().unwrap());
        assert_eq!(keys.upload_token().unwrap(), None);
        assert!(!file.exists());
    }
}
