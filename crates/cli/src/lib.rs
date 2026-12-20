//! The host side of clanka: config and key setup, the companion's model over
//! OpenAI-compatible HTTP, the turn protocol shared by hosts, and the MCP and
//! terminal front ends. The `clanka` binary and the Hermes extension use it.

pub mod chat;
pub mod diagnostics;
pub mod lint;
pub mod llm;
pub mod mcp;
pub mod ooc;
pub mod setup;
/// Program status over OSC 7501, from jfalava-ui-clap.
pub use jfalava_ui_clap::status;
pub mod triage;
pub mod turn;
pub mod ui;
