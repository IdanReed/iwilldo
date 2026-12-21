//! Key strings: `modifier-…-key`, the syntax gpui keymaps use, and key
//! sequences (`"g t"`: chords separated by spaces).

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

/// The longest key sequence a binding may have.
pub const MAX_SEQUENCE: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyError {
    Empty,
    UnknownModifier(String),
    RepeatedModifier(String),
    UnknownKey(String),
    /// More than [`MAX_SEQUENCE`] chords.
    TooLong(usize),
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
            KeyError::TooLong(n) => write!(
                f,
                "a sequence of {n} keys is too long (at most {MAX_SEQUENCE})"
            ),
        }
    }
}

/// The canonical spelling of one key (a chord): lower-case, modifiers in the
/// order ctrl, alt, shift, super (`"Shift-Ctrl-K"` → `"ctrl-shift-k"`,
/// `"Ctrl-N"` → `"ctrl-n"`). A lone upper-case letter is that letter with
/// shift, as in the fork's `O`/`S`/`T` shortcuts (`"O"` → `"shift-o"`), so
/// `"J"` and `"shift-j"` are one key. Shifted punctuation is the character
/// itself (`"?"`, `"@"`).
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
            // A lone "O" is shift+o; with modifiers, "Ctrl-N" is ctrl+n
            // (spell "ctrl-shift-n" for the shifted one).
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

/// The canonical spelling of a key sequence: each chord canonical, joined by
/// one space (`"g  T"` → `"g shift-t"`). A single key is a sequence of one.
///
/// # Errors
/// If any chord is invalid, or the sequence is longer than [`MAX_SEQUENCE`].
pub fn canonical_sequence(raw: &str) -> Result<String, KeyError> {
    let chords: Vec<&str> = raw.split_whitespace().collect();
    if chords.is_empty() {
        return Err(KeyError::Empty);
    }
    if chords.len() > MAX_SEQUENCE {
        return Err(KeyError::TooLong(chords.len()));
    }
    let canonical = chords
        .into_iter()
        .map(canonical_key)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(canonical.join(" "))
}

/// A canonical key or sequence for people: `ctrl-j` → `Ctrl-j`, `space` →
/// `Space`, `shift-o` → `O`, `g shift-t` → `g T`.
pub fn display(sequence: &str) -> String {
    sequence
        .split(' ')
        .map(display_chord)
        .collect::<Vec<_>>()
        .join(" ")
}

fn display_chord(chord: &str) -> String {
    let (mods, key) = match chord.strip_suffix('-') {
        Some(rest) if rest.is_empty() || rest.ends_with('-') => {
            (rest.strip_suffix('-').unwrap_or(""), "-")
        }
        _ => chord.rsplit_once('-').unwrap_or(("", chord)),
    };
    let mut mods: Vec<&str> = mods.split('-').filter(|m| !m.is_empty()).collect();
    let mut key = if key.chars().count() > 1 {
        capitalise(key)
    } else {
        key.to_owned()
    };
    // shift + a letter reads as the capital letter.
    if key.chars().count() == 1
        && key.chars().all(char::is_alphabetic)
        && let Some(i) = mods.iter().position(|m| *m == "shift")
    {
        mods.remove(i);
        key = key.to_uppercase();
    }
    let mut parts: Vec<String> = mods.iter().map(|m| capitalise(m)).collect();
    parts.push(key);
    parts.join("-")
}

fn capitalise(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
