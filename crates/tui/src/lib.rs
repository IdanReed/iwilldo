//! `iwilldo-tui`: the ratatui shell and the `iwilldo` CLI (PLAN §5, the
//! matrix's TUI column; `docs/tui.md`).
//!
//! The TUI renders the core's view model and turns keys into core events
//! through the shared keymap (`iwilldo-config`); the runtime
//! (`iwilldo-runtime`) runs the core and performs its effects. Nothing here
//! decides what a key, a row or a dialog means: that is the core's.

pub mod app;
pub mod cli;
pub mod edit;
mod editor_process;
pub mod external;
pub mod forms;
pub mod keys;
pub mod render;
#[cfg(test)]
mod sample;
pub mod settings;
mod term;
mod terminal_colors;
pub mod ui;

pub use app::{Action, App};
