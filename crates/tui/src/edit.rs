//! A one-line text editor with a cursor and the usual readline keys. The
//! text stays in the shell until it is submitted (core.md §Editing).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Text and a cursor (a char index).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineEditor {
    text: String,
    cursor: usize,
}

/// What a key did to the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edited {
    /// The text changed.
    Changed,
    /// Only the cursor moved.
    Moved,
    /// Not an editing key.
    Ignored,
}

impl LineEditor {
    /// `text` with the cursor at its end.
    pub fn new(text: &str) -> LineEditor {
        LineEditor {
            text: text.to_owned(),
            cursor: text.chars().count(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The cursor, in chars from the start.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The text before the cursor.
    pub fn before_cursor(&self) -> &str {
        &self.text[..self.byte(self.cursor)]
    }

    pub fn set(&mut self, text: &str) {
        *self = LineEditor::new(text);
    }

    fn byte(&self, chars: usize) -> usize {
        self.text
            .char_indices()
            .nth(chars)
            .map_or(self.text.len(), |(i, _)| i)
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn insert(&mut self, c: char) {
        let at = self.byte(self.cursor);
        self.text.insert(at, c);
        self.cursor += 1;
    }

    fn remove_range(&mut self, from: usize, to: usize) -> bool {
        if from >= to {
            return false;
        }
        let (a, b) = (self.byte(from), self.byte(to));
        self.text.replace_range(a..b, "");
        self.cursor = from;
        true
    }

    /// The start of the word before the cursor.
    fn word_back(&self) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor;
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    }

    /// The end of the word after the cursor.
    fn word_forward(&self) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        i
    }

    /// Applies an editing key: characters, Backspace/Delete, the arrows,
    /// Home/End, Ctrl-a/e (start/end), Ctrl-b/f, Alt-b/f and Ctrl-arrows
    /// (by word), Ctrl-u/k (delete to the start/end), Ctrl-w and
    /// Alt-Backspace (delete a word). `multiline`: Alt-Enter inserts a
    /// newline.
    pub fn handle(&mut self, key: &KeyEvent, multiline: bool) -> Edited {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let moved = |me: &mut LineEditor, to: usize| {
            if me.cursor == to {
                Edited::Ignored
            } else {
                me.cursor = to;
                Edited::Moved
            }
        };
        let changed = |did: bool| {
            if did {
                Edited::Changed
            } else {
                Edited::Ignored
            }
        };
        match key.code {
            KeyCode::Enter if alt && multiline => {
                self.insert('\n');
                Edited::Changed
            }
            KeyCode::Char('a') if ctrl => moved(self, 0),
            KeyCode::Char('e') if ctrl => {
                let end = self.len();
                moved(self, end)
            }
            KeyCode::Char('b') if ctrl => moved(self, self.cursor.saturating_sub(1)),
            KeyCode::Char('f') if ctrl => {
                let to = (self.cursor + 1).min(self.len());
                moved(self, to)
            }
            KeyCode::Char('b') if alt => {
                let to = self.word_back();
                moved(self, to)
            }
            KeyCode::Char('f') if alt => {
                let to = self.word_forward();
                moved(self, to)
            }
            KeyCode::Char('u') if ctrl => {
                let cursor = self.cursor;
                changed(self.remove_range(0, cursor))
            }
            KeyCode::Char('k') if ctrl => {
                let (cursor, end) = (self.cursor, self.len());
                let did = self.remove_range(cursor, end);
                self.cursor = cursor;
                changed(did)
            }
            KeyCode::Char('w') if ctrl => {
                let (from, to) = (self.word_back(), self.cursor);
                changed(self.remove_range(from, to))
            }
            KeyCode::Backspace if alt || ctrl => {
                let (from, to) = (self.word_back(), self.cursor);
                changed(self.remove_range(from, to))
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                self.insert(c);
                Edited::Changed
            }
            KeyCode::Backspace => {
                let to = self.cursor;
                changed(to > 0 && self.remove_range(to - 1, to))
            }
            KeyCode::Delete => {
                let from = self.cursor;
                let did = from < self.len() && self.remove_range(from, from + 1);
                changed(did)
            }
            KeyCode::Left if ctrl => {
                let to = self.word_back();
                moved(self, to)
            }
            KeyCode::Right if ctrl => {
                let to = self.word_forward();
                moved(self, to)
            }
            KeyCode::Left => moved(self, self.cursor.saturating_sub(1)),
            KeyCode::Right => {
                let to = (self.cursor + 1).min(self.len());
                moved(self, to)
            }
            KeyCode::Home => moved(self, 0),
            KeyCode::End => {
                let end = self.len();
                moved(self, end)
            }
            _ => Edited::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn typed(e: &mut LineEditor, s: &str) {
        for c in s.chars() {
            e.handle(&key(KeyCode::Char(c), KeyModifiers::NONE), false);
        }
    }

    #[test]
    fn readline_keys_edit_at_the_cursor() {
        let none = KeyModifiers::NONE;
        let ctrl = KeyModifiers::CONTROL;
        let alt = KeyModifiers::ALT;
        let mut e = LineEditor::new("Buy milk");
        assert_eq!(e.cursor(), 8);
        e.handle(&key(KeyCode::Left, none), false);
        e.handle(&key(KeyCode::Left, none), false);
        typed(&mut e, "XY");
        assert_eq!(e.text(), "Buy miXYlk");
        assert_eq!(e.before_cursor(), "Buy miXY");
        e.handle(&key(KeyCode::Backspace, none), false);
        e.handle(&key(KeyCode::Delete, none), false);
        assert_eq!(e.text(), "Buy miXk");
        e.handle(&key(KeyCode::Char('a'), ctrl), false);
        typed(&mut e, "> ");
        assert_eq!(e.text(), "> Buy miXk");
        e.handle(&key(KeyCode::Char('e'), ctrl), false);
        assert_eq!(
            e.handle(&key(KeyCode::Char('w'), ctrl), false),
            Edited::Changed
        );
        assert_eq!(e.text(), "> Buy ");
        e.handle(&key(KeyCode::Char('b'), alt), false);
        assert_eq!(e.before_cursor(), "> ");
        e.handle(&key(KeyCode::Char('k'), ctrl), false);
        assert_eq!(e.text(), "> ");
        typed(&mut e, "ünï");
        e.handle(&key(KeyCode::Home, none), false);
        e.handle(&key(KeyCode::Char('u'), ctrl), false);
        assert_eq!(e.text(), "> ünï", "nothing before the cursor");
        e.handle(&key(KeyCode::End, none), false);
        e.handle(&key(KeyCode::Char('u'), ctrl), false);
        assert_eq!(e.text(), "");
        assert_eq!(
            e.handle(&key(KeyCode::Backspace, none), false),
            Edited::Ignored
        );
        // Alt-Enter is a newline only where newlines are allowed.
        assert_eq!(e.handle(&key(KeyCode::Enter, alt), false), Edited::Ignored);
        e.handle(&key(KeyCode::Enter, alt), true);
        assert_eq!(e.text(), "\n");
        assert_eq!(e.handle(&key(KeyCode::F(2), none), false), Edited::Ignored);
    }
}
