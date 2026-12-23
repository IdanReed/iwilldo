//! `iwilldo-config`'s keymap as gpui key bindings: every binding (key
//! sequences included, which gpui supports natively) dispatches
//! [`RunCommand`], which the view forwards as `Event::Command`.
//!
//! Text fields are never inside [`PANES_CONTEXT`] (they're siblings of the
//! panes), so typing never triggers a command.

use std::rc::Rc;

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, actions};
use iwilldo_config::Keymap;
use iwilldo_core::CommandId;

/// The panes' key context: the keymap applies here.
pub const PANES_CONTEXT: &str = "IWillDoPanes";
/// Kept for the M2 name of the panes' context.
pub const LISTS_CONTEXT: &str = PANES_CONTEXT;
/// The text line (capture, the one-line editor, the search box).
pub const LINE_CONTEXT: &str = "IWillDoLine";
/// Dialogs and Settings: Escape cancels.
pub const FORM_CONTEXT: &str = "IWillDoForm";
/// A dialog with no field in focus: Enter answers it.
pub const MODAL_KEYS_CONTEXT: &str = "IWillDoModalKeys";
/// The quick-add popup.
pub const QUICK_ADD_CONTEXT: &str = "IWillDoQuickAdd";

/// The capture sheet's "when": the arrows choose, Enter adds.
pub const QUICK_ADD_WHEN_CONTEXT: &str = "IWillDoQuickAddWhen";
/// The capture sheet's calendar: the arrows move the day, Enter adds.
pub const QUICK_ADD_CALENDAR_CONTEXT: &str = "IWillDoQuickAddCalendar";

/// The quick-add window with no space to add to: Enter opens the main window.
pub const QUICK_ADD_NOTICE_CONTEXT: &str = "IWillDoQuickAddNotice";

/// An arrow key in the capture sheet's calendar.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = iwilldo, no_json)]
pub struct MoveDay {
    pub days: i64,
}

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
        CancelInput,
        /// Escape in a dialog or Settings.
        CancelForm,
        /// Enter in a dialog without a focused field.
        SubmitForm,
        /// Escape in the quick-add popup: close its date picker, then it.
        CloseQuickAdd,
        /// Tab in the quick-add popup.
        NextField,
        /// Shift-Tab in the quick-add popup.
        PreviousField,
        /// Right or Down in the popup's "when".
        NextWhen,
        /// Left or Up in the popup's "when".
        PreviousWhen
    ]
);

/// Binds `keymap` in the panes' context, and the fixed keys of the line,
/// dialogs and the quick-add popup. Returns the bindings gpui refused (as
/// messages to show).
///
/// # Panics
/// Never: the context predicates are constants.
pub fn bind(keymap: &Keymap, cx: &mut App) -> Vec<String> {
    let context = Rc::new(
        KeyBindingContextPredicate::parse(PANES_CONTEXT).expect("a plain context name parses"),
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
    bindings.extend([
        KeyBinding::new("escape", CancelInput, Some(LINE_CONTEXT)),
        KeyBinding::new("escape", CancelForm, Some(FORM_CONTEXT)),
        KeyBinding::new("enter", SubmitForm, Some(MODAL_KEYS_CONTEXT)),
        KeyBinding::new("escape", CloseQuickAdd, Some(QUICK_ADD_CONTEXT)),
        KeyBinding::new("tab", NextField, Some(QUICK_ADD_CONTEXT)),
        KeyBinding::new("shift-tab", PreviousField, Some(QUICK_ADD_CONTEXT)),
        KeyBinding::new("enter", SubmitForm, Some(QUICK_ADD_WHEN_CONTEXT)),
        KeyBinding::new("enter", SubmitForm, Some(QUICK_ADD_CALENDAR_CONTEXT)),
        KeyBinding::new("enter", SubmitForm, Some(QUICK_ADD_NOTICE_CONTEXT)),
    ]);
    for (key, next) in [
        ("right", true),
        ("down", true),
        ("left", false),
        ("up", false),
    ] {
        let context = Some(QUICK_ADD_WHEN_CONTEXT);
        bindings.push(if next {
            KeyBinding::new(key, NextWhen, context)
        } else {
            KeyBinding::new(key, PreviousWhen, context)
        });
    }
    for (key, days) in [("right", 1), ("down", 7), ("left", -1), ("up", -7)] {
        bindings.push(KeyBinding::new(
            key,
            MoveDay { days },
            Some(QUICK_ADD_CALENDAR_CONTEXT),
        ));
    }
    cx.bind_keys(bindings);
    problems
}
