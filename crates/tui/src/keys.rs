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

    /// Every canonical chord the default keymap uses becomes a key event
    /// that reads back as the same chord.
    #[test]
    fn every_default_chord_round_trips() {
        for &command in iwilldo_core::CommandId::ALL {
            for keys in command.default_keys() {
                let canonical = iwilldo_config::canonical_sequence(keys).unwrap();
                for chord in canonical.split(' ') {
                    assert_eq!(
                        key_string(&event(chord)).as_deref(),
                        Some(chord),
                        "{command:?} {keys}"
                    );
                }
            }
        }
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

/// The key event a terminal sends for a canonical chord (`ctrl-j`,
/// `shift-o` as 'O', `?`), for tests.
#[cfg(test)]
pub fn event(chord: &str) -> KeyEvent {
    let mut modifiers = KeyModifiers::NONE;
    let mut rest = chord;
    for (prefix, m) in [
        ("ctrl-", KeyModifiers::CONTROL),
        ("alt-", KeyModifiers::ALT),
        ("shift-", KeyModifiers::SHIFT),
        ("super-", KeyModifiers::SUPER),
    ] {
        if let Some(r) = rest.strip_prefix(prefix).filter(|r| !r.is_empty()) {
            modifiers |= m;
            rest = r;
        }
    }
    let code = match rest {
        "space" => KeyCode::Char(' '),
        "enter" => KeyCode::Enter,
        "tab" => KeyCode::Tab,
        "escape" => KeyCode::Esc,
        "backspace" => KeyCode::Backspace,
        "delete" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        f if f.len() > 1 && f.starts_with('f') => KeyCode::F(f[1..].parse().unwrap()),
        c => {
            let ch = c.chars().next().unwrap();
            if modifiers.contains(KeyModifiers::SHIFT) && ch.is_ascii_lowercase() {
                KeyCode::Char(ch.to_ascii_uppercase())
            } else {
                KeyCode::Char(ch)
            }
        }
    };
    KeyEvent::new(code, modifiers)
}
