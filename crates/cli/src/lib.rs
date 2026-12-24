//! The host side of clanka: config and key setup, the companion's model over
//! OpenAI-compatible HTTP, one exchange of a conversation, and the MCP front
//! end. The `clanka-engine` binary uses it.

pub mod diagnostics;
pub mod llm;
pub mod mcp;
pub mod setup;
/// Program status over OSC 7501, from jfalava-ui-clap.
pub use jfalava_ui_clap::status;
pub mod turn;
pub mod ui;
