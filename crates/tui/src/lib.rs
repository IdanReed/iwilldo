//! `iwilldo-tui`: the ratatui shell and the `iwilldo` CLI.
//!
//! The TUI renders the core's view model and turns keys into core events
//! through the shared keymap (`iwilldo-config`); the runtime
//! (`iwilldo-runtime`) runs the core and performs its effects. This is the
//! M2 minimal shell (sources, plan, detail, dialogs and overlays as plain
//! text); M3 builds the full TUI on it.

pub mod app;
pub mod cli;
pub mod keys;
#[cfg(test)]
mod sample;
pub mod ui;

pub use app::{Action, App};
