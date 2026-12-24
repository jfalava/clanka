//! What `clanka-engine` reads and how it talks to a terminal.

pub mod setup;
pub mod soul;
/// Program status over OSC 7501, from jfalava-ui-clap.
pub use jfalava_ui_clap::status;
pub mod ui;
