//! `iwilldo-config`'s keymap as gpui key bindings: every binding (key
//! sequences included, which gpui supports natively) dispatches
//! [`RunCommand`], which the view forwards as `Event::Command`.

use std::rc::Rc;

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, actions};
use iwilldo_config::Keymap;
use iwilldo_core::CommandId;

/// The key context of the panes. Bindings apply only there, so typing in
/// the text line never triggers a command.
pub const LISTS_CONTEXT: &str = "IWillDoPanes";
/// The key context around the text line.
pub const LINE_CONTEXT: &str = "IWillDoLine";

/// A core command, from a key binding.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = iwilldo, no_json)]
pub struct RunCommand {
    pub command: CommandId,
}

actions!(
    iwilldo,
    [
        /// Escape in the text line: cancel the editor, close search, or
        /// clear the capture.
        CancelInput
    ]
);

/// Binds `keymap` in the panes' context, and Escape on the text line.
/// Returns the bindings gpui refused (as messages to show).
///
/// # Panics
/// Never: the context predicates are constants.
pub fn bind(keymap: &Keymap, cx: &mut App) -> Vec<String> {
    let context = Rc::new(
        KeyBindingContextPredicate::parse(LISTS_CONTEXT).expect("a plain context name parses"),
    );
    let mut bindings = Vec::new();
    let mut problems = Vec::new();
    for (keys, binding) in keymap.bindings() {
        match KeyBinding::load(
            keys,
            Box::new(RunCommand {
                command: binding.command,
            }),
            Some(Rc::clone(&context)),
            false,
            None,
            cx,
        ) {
            Ok(binding) => bindings.push(binding),
            Err(e) => problems.push(format!("keymap: gpui can't bind {keys:?}: {e}")),
        }
    }
    bindings.push(KeyBinding::new("escape", CancelInput, Some(LINE_CONTEXT)));
    cx.bind_keys(bindings);
    problems
}
