//! `iwilldo-tui`: the ratatui shell and the `iwilldo` CLI.
//!
//! The TUI renders the core's view model and turns keys into core events
//! through the shared keymap (`iwilldo-config`); the runtime
//! (`iwilldo-runtime`) runs the core and performs its effects.

pub mod app;
pub mod cli;
pub mod keys;
pub mod ui;

pub use app::{Action, App, Mode};
