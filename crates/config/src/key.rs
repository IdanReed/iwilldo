//! Key strings: `modifier-…-key`, the syntax gpui keymaps use.

use std::fmt;

/// Modifiers in canonical order.
const MODIFIERS: [&str; 4] = ["ctrl", "alt", "shift", "super"];

/// Named keys (besides single characters).
const NAMED: [&str; 27] = [
    "space",
    "enter",
    "tab",
    "escape",
    "backspace",
    "delete",
    "insert",
    "home",
    "end",
    "pageup",
    "pagedown",
    "up",
    "down",
    "left",
    "right",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyError {
    Empty,
    UnknownModifier(String),
    RepeatedModifier(String),
    UnknownKey(String),
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyError::Empty => write!(f, "no key"),
            KeyError::UnknownModifier(m) => {
                write!(f, "unknown modifier {m:?} (use {})", MODIFIERS.join(", "))
            }
            KeyError::RepeatedModifier(m) => write!(f, "modifier {m:?} given twice"),
            KeyError::UnknownKey(k) => write!(
                f,
                "unknown key {k:?} (use one character or one of: {})",
                NAMED.join(", ")
            ),
        }
    }
}

/// The canonical spelling of a key string: lower-case, modifiers in the order
/// ctrl, alt, shift, super (`"Shift-Ctrl-K"` → `"ctrl-shift-k"`,
/// `"Ctrl-N"` → `"ctrl-n"`). A lone upper-case letter is that letter with
/// shift, as in the fork's `O`/`S`/`T` shortcuts (`"O"` → `"shift-o"`).
///
/// # Errors
/// If the string isn't `modifier-…-key` with known modifiers and a known key.
pub fn canonical_key(raw: &str) -> Result<String, KeyError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(KeyError::Empty);
    }
    // The key itself may be "-" ("-", "ctrl--").
    let (mods, key) = match raw.strip_suffix('-') {
        Some(rest) if rest.is_empty() || rest.ends_with('-') => {
            (rest.strip_suffix('-').unwrap_or(""), "-".to_owned())
        }
        _ => match raw.rsplit_once('-') {
            Some((mods, key)) => (mods, key.to_owned()),
            None => ("", raw.to_owned()),
        },
    };
    let mut held = [false; 4];
    for m in mods.split('-').filter(|m| !m.is_empty()) {
        let lower = m.to_ascii_lowercase();
        let lower = match lower.as_str() {
            "control" => "ctrl".to_owned(),
            "cmd" | "win" | "meta" => "super".to_owned(),
            "option" => "alt".to_owned(),
            _ => lower,
        };
        let Some(i) = MODIFIERS.iter().position(|x| *x == lower) else {
            return Err(KeyError::UnknownModifier(m.to_owned()));
        };
        if held[i] {
            return Err(KeyError::RepeatedModifier(m.to_owned()));
        }
        held[i] = true;
    }
    let mut chars = key.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_uppercase() => {
            if mods.is_empty() {
                held[2] = true;
            }
            c.to_lowercase().collect()
        }
        (Some(c), None) if !c.is_control() && !c.is_whitespace() => c.to_string(),
        (Some(_), Some(_)) => {
            let lower = key.to_ascii_lowercase();
            let lower = match lower.as_str() {
                "esc" => "escape".to_owned(),
                "return" => "enter".to_owned(),
                "pgup" => "pageup".to_owned(),
                "pgdown" => "pagedown".to_owned(),
                "del" => "delete".to_owned(),
                _ => lower,
            };
            if NAMED.contains(&lower.as_str()) {
                lower
            } else {
                return Err(KeyError::UnknownKey(key));
            }
        }
        _ => return Err(KeyError::UnknownKey(key)),
    };
    let mut out = String::new();
    for (i, m) in MODIFIERS.iter().enumerate() {
        if held[i] {
            out.push_str(m);
            out.push('-');
        }
    }
    out.push_str(&key);
    Ok(out)
}
