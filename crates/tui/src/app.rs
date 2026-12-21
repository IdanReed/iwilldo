//! The TUI's state: the latest view model, the input mode, and how keys
//! become core events. No behaviour lives here: keys map to the core's
//! commands through the shared keymap, and the core decides what they do.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use iwilldo_config::Keymap;
use iwilldo_spike_core::{Event, ListId, ViewModel};

use crate::keys::key_string;

/// Keys the shell itself handles in normal mode, before the keymap.
pub const ADD_KEY: char = 'a';
pub const QUIT_KEY: char = 'q';

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// The one-line "add to Inbox" input, with what's typed so far.
    Adding(String),
}

/// What a key asks the shell to do.
#[derive(Debug)]
pub enum Action {
    Send(Event),
    Quit,
}

pub struct App {
    pub vm: ViewModel,
    pub keymap: Keymap,
    pub mode: Mode,
    /// Shell-level problems to show (config issues, a degraded watcher).
    pub notices: Vec<String>,
}

impl App {
    pub fn new(keymap: Keymap, notices: Vec<String>) -> App {
        App {
            vm: ViewModel::default(),
            keymap,
            mode: Mode::Normal,
            notices,
        }
    }

    /// Handles one key press.
    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Action> {
        if key.kind == KeyEventKind::Release {
            return Vec::new();
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match &mut self.mode {
            Mode::Adding(text) => match key.code {
                KeyCode::Esc => self.mode = Mode::Normal,
                KeyCode::Char('c') if ctrl => self.mode = Mode::Normal,
                KeyCode::Enter => {
                    let title = std::mem::take(text);
                    self.mode = Mode::Normal;
                    return vec![Action::Send(Event::Add {
                        list: ListId::Inbox,
                        title,
                    })];
                }
                KeyCode::Backspace => {
                    text.pop();
                }
                KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                    text.push(c);
                }
                _ => {}
            },
            Mode::Normal => match key.code {
                KeyCode::Char(QUIT_KEY) if key.modifiers.is_empty() => return vec![Action::Quit],
                KeyCode::Char('c') if ctrl => return vec![Action::Quit],
                KeyCode::Char(ADD_KEY) if key.modifiers.is_empty() => {
                    self.mode = Mode::Adding(String::new());
                }
                _ => {
                    if let Some(command) =
                        key_string(&key).and_then(|k| self.keymap.command_for(&k))
                    {
                        return vec![Action::Send(Event::Command { command })];
                    }
                }
            },
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use iwilldo_spike_core::CommandId;

    use super::*;

    fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> Vec<Action> {
        app.on_key(KeyEvent::new(code, modifiers))
    }

    #[test]
    fn default_keymap_sends_core_commands() {
        let mut app = App::new(Keymap::default(), Vec::new());
        for (code, modifiers, expected) in [
            (KeyCode::Char('j'), KeyModifiers::NONE, CommandId::FocusNext),
            (KeyCode::Char('k'), KeyModifiers::NONE, CommandId::FocusPrev),
            (
                KeyCode::Char('h'),
                KeyModifiers::NONE,
                CommandId::FocusOtherList,
            ),
            (
                KeyCode::Char('l'),
                KeyModifiers::NONE,
                CommandId::FocusOtherList,
            ),
            (
                KeyCode::Char('j'),
                KeyModifiers::CONTROL,
                CommandId::MoveDown,
            ),
            (KeyCode::Char('k'), KeyModifiers::CONTROL, CommandId::MoveUp),
            (
                KeyCode::Char('h'),
                KeyModifiers::CONTROL,
                CommandId::MoveToOtherList,
            ),
            (
                KeyCode::Char('l'),
                KeyModifiers::CONTROL,
                CommandId::MoveToOtherList,
            ),
            (
                KeyCode::Char(' '),
                KeyModifiers::NONE,
                CommandId::ToggleDone,
            ),
        ] {
            let actions = press(&mut app, code, modifiers);
            assert!(
                matches!(actions.as_slice(), [Action::Send(Event::Command { command })] if *command == expected),
                "{code:?} {modifiers:?} -> {actions:?}"
            );
        }
        assert!(press(&mut app, KeyCode::Char('x'), KeyModifiers::NONE).is_empty());
    }

    #[test]
    fn a_opens_the_input_and_enter_adds_to_inbox() {
        let mut app = App::new(Keymap::default(), Vec::new());
        press(&mut app, KeyCode::Char('a'), KeyModifiers::NONE);
        assert_eq!(app.mode, Mode::Adding(String::new()));
        for c in "milkk".chars() {
            assert!(press(&mut app, KeyCode::Char(c), KeyModifiers::NONE).is_empty());
        }
        press(&mut app, KeyCode::Backspace, KeyModifiers::NONE);
        // 'j' and space are text here, not commands.
        press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
        let actions = press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(
            matches!(actions.as_slice(), [Action::Send(Event::Add { list: ListId::Inbox, title })] if title == "milk j"),
            "{actions:?}"
        );
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn escape_cancels_and_q_quits() {
        let mut app = App::new(Keymap::default(), Vec::new());
        press(&mut app, KeyCode::Char('a'), KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('q'), KeyModifiers::NONE);
        assert_eq!(app.mode, Mode::Adding("q".into()));
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.mode, Mode::Normal);
        assert!(matches!(
            press(&mut app, KeyCode::Char('q'), KeyModifiers::NONE).as_slice(),
            [Action::Quit]
        ));
    }

    #[test]
    fn remapped_keys_follow_the_config() {
        let loaded = iwilldo_config::parse("[keymap]\nx = \"toggle_done\"\nspace = \"none\"\n");
        let mut app = App::new(loaded.config.keymap, Vec::new());
        assert!(press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE).is_empty());
        assert!(matches!(
            press(&mut app, KeyCode::Char('x'), KeyModifiers::NONE).as_slice(),
            [Action::Send(Event::Command {
                command: CommandId::ToggleDone
            })]
        ));
    }
}
