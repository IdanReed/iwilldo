//! `iwilldo-config`'s keymap as gpui key bindings: every binding dispatches
//! [`RunCommand`], which the lists view forwards as `Event::Command`.

use std::rc::Rc;

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate};
use iwilldo_config::Keymap;
use iwilldo_spike_core::CommandId;

/// The key context of the task lists. Bindings apply only there, so typing
/// in the add input never triggers a command.
pub const LISTS_CONTEXT: &str = "TaskLists";

/// A core command, from a key binding.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = iwilldo, no_json)]
pub struct RunCommand {
    pub command: CommandId,
}

/// Binds `keymap` in the lists' context. Returns the bindings gpui refused
/// (as messages to show).
///
/// # Panics
/// Never: the context predicate is a constant.
pub fn bind(keymap: &Keymap, cx: &mut App) -> Vec<String> {
    let context = Rc::new(
        KeyBindingContextPredicate::parse(LISTS_CONTEXT).expect("a plain context name parses"),
    );
    let mut bindings = Vec::new();
    let mut problems = Vec::new();
    for (key, command) in keymap.bindings() {
        match KeyBinding::load(
            key,
            Box::new(RunCommand { command }),
            Some(Rc::clone(&context)),
            false,
            None,
            cx,
        ) {
            Ok(binding) => bindings.push(binding),
            Err(e) => problems.push(format!("keymap: gpui can't bind {key:?}: {e}")),
        }
    }
    cx.bind_keys(bindings);
    problems
}
