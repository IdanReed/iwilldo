//! crossterm key events → `iwilldo-config` key strings.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The canonical key string for `key` (`"ctrl-j"`, `"shift-o"`, `"space"`),
/// or `None` for keys the keymap can't name.
pub fn key_string(key: &KeyEvent) -> Option<String> {
    let mut shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let name = match key.code {
        KeyCode::Char(' ') => "space".to_owned(),
        KeyCode::Char(c) if c.is_uppercase() => {
            // Terminals report Shift+o as 'O', with or without SHIFT.
            shift = true;
            c.to_lowercase().collect()
        }
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Enter => "enter".to_owned(),
        KeyCode::Tab => "tab".to_owned(),
        KeyCode::BackTab => {
            shift = true;
            "tab".to_owned()
        }
        KeyCode::Esc => "escape".to_owned(),
        KeyCode::Backspace => "backspace".to_owned(),
        KeyCode::Delete => "delete".to_owned(),
        KeyCode::Insert => "insert".to_owned(),
        KeyCode::Home => "home".to_owned(),
        KeyCode::End => "end".to_owned(),
        KeyCode::PageUp => "pageup".to_owned(),
        KeyCode::PageDown => "pagedown".to_owned(),
        KeyCode::Up => "up".to_owned(),
        KeyCode::Down => "down".to_owned(),
        KeyCode::Left => "left".to_owned(),
        KeyCode::Right => "right".to_owned(),
        KeyCode::F(n @ 1..=12) => format!("f{n}"),
        _ => return None,
    };
    // Shifted punctuation ('?', '!') already is the shifted character.
    if matches!(key.code, KeyCode::Char(c) if !c.is_alphabetic() && c != ' ') {
        shift = false;
    }
    let mut out = String::new();
    for (held, name) in [
        (key.modifiers.contains(KeyModifiers::CONTROL), "ctrl-"),
        (key.modifiers.contains(KeyModifiers::ALT), "alt-"),
        (shift, "shift-"),
        (key.modifiers.contains(KeyModifiers::SUPER), "super-"),
    ] {
        if held {
            out.push_str(name);
        }
    }
    out.push_str(&name);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Option<String> {
        key_string(&KeyEvent::new(code, modifiers))
    }

    #[test]
    fn keys_use_the_config_spelling() {
        let none = KeyModifiers::NONE;
        assert_eq!(key(KeyCode::Char('j'), none).as_deref(), Some("j"));
        assert_eq!(
            key(KeyCode::Char('j'), KeyModifiers::CONTROL).as_deref(),
            Some("ctrl-j")
        );
        assert_eq!(key(KeyCode::Char(' '), none).as_deref(), Some("space"));
        assert_eq!(key(KeyCode::Char('O'), none).as_deref(), Some("shift-o"));
        assert_eq!(
            key(KeyCode::Char('O'), KeyModifiers::SHIFT).as_deref(),
            Some("shift-o")
        );
        assert_eq!(
            key(KeyCode::Char('?'), KeyModifiers::SHIFT).as_deref(),
            Some("?")
        );
        assert_eq!(
            key(KeyCode::Up, KeyModifiers::CONTROL | KeyModifiers::ALT).as_deref(),
            Some("ctrl-alt-up")
        );
        assert_eq!(key(KeyCode::F(5), none).as_deref(), Some("f5"));
        assert_eq!(key(KeyCode::CapsLock, none), None);
        // Every spelling here is what iwilldo-config calls canonical.
        for k in ["j", "ctrl-j", "space", "shift-o", "?", "ctrl-alt-up", "f5"] {
            assert_eq!(iwilldo_config::canonical_key(k).as_deref(), Ok(k));
        }
    }
}
