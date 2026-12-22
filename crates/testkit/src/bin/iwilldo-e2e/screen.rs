//! A minimal terminal screen: enough of VT100/xterm to follow what
//! ratatui on crossterm draws (cursor moves, erases, text; colours and
//! modes ignored), so a test reads the screen as a user sees it. ratatui
//! redraws only the cells that changed, so a title often never appears
//! whole in the raw output.

pub struct Screen {
    cols: usize,
    rows: usize,
    cells: Vec<Vec<char>>,
    row: usize,
    col: usize,
    /// An unfinished escape sequence or UTF-8 character from the last
    /// chunk.
    pending: Vec<u8>,
}

impl Screen {
    pub fn new(cols: u16, rows: u16) -> Screen {
        let (cols, rows) = (usize::from(cols), usize::from(rows));
        Screen {
            cols,
            rows,
            cells: vec![vec![' '; cols]; rows],
            row: 0,
            col: 0,
            pending: Vec::new(),
        }
    }

    /// The screen's lines (trailing spaces kept).
    pub fn lines(&self) -> Vec<String> {
        self.cells.iter().map(|r| r.iter().collect()).collect()
    }

    pub fn contains(&self, needle: &str) -> bool {
        self.cells
            .iter()
            .any(|r| r.iter().collect::<String>().contains(needle))
    }

    fn put(&mut self, c: char) {
        if self.col >= self.cols {
            self.col = 0;
            self.row = (self.row + 1).min(self.rows - 1);
        }
        self.cells[self.row][self.col] = c;
        self.col += 1;
    }

    fn erase_line(&mut self, mode: u16) {
        let row = &mut self.cells[self.row];
        let range = match mode {
            1 => 0..(self.col + 1).min(self.cols),
            2 => 0..self.cols,
            _ => self.col.min(self.cols)..self.cols,
        };
        for c in &mut row[range] {
            *c = ' ';
        }
    }

    fn erase_screen(&mut self, mode: u16) {
        match mode {
            1 => {
                for r in 0..self.row {
                    self.cells[r].fill(' ');
                }
                self.erase_line(1);
            }
            2 | 3 => {
                for r in &mut self.cells {
                    r.fill(' ');
                }
            }
            _ => {
                self.erase_line(0);
                for r in self.row + 1..self.rows {
                    self.cells[r].fill(' ');
                }
            }
        }
    }

    fn csi(&mut self, params: &[u16], private: bool, fin: u8) {
        let p = |i: usize, default: u16| {
            params
                .get(i)
                .copied()
                .filter(|v| *v != 0)
                .unwrap_or(default)
        };
        if private {
            return; // modes (?25l, ?1049h …)
        }
        match fin {
            b'H' | b'f' => {
                self.row = usize::from(p(0, 1) - 1).min(self.rows - 1);
                self.col = usize::from(p(1, 1) - 1).min(self.cols - 1);
            }
            b'A' => self.row = self.row.saturating_sub(usize::from(p(0, 1))),
            b'B' => self.row = (self.row + usize::from(p(0, 1))).min(self.rows - 1),
            b'C' => self.col = (self.col + usize::from(p(0, 1))).min(self.cols - 1),
            b'D' => self.col = self.col.saturating_sub(usize::from(p(0, 1))),
            b'G' => self.col = usize::from(p(0, 1) - 1).min(self.cols - 1),
            b'd' => self.row = usize::from(p(0, 1) - 1).min(self.rows - 1),
            b'J' => self.erase_screen(params.first().copied().unwrap_or(0)),
            b'K' => self.erase_line(params.first().copied().unwrap_or(0)),
            _ => {} // colours (m) and the rest
        }
    }

    /// Feeds output bytes.
    pub fn feed(&mut self, bytes: &[u8]) {
        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(bytes);
        let mut i = 0;
        while i < data.len() {
            let b = data[i];
            match b {
                0x1b => {
                    let Some(&next) = data.get(i + 1) else {
                        self.pending = data[i..].to_vec();
                        return;
                    };
                    if next == b'[' {
                        // CSI: parameters, then a final byte 0x40..=0x7e.
                        let mut j = i + 2;
                        let private = data
                            .get(j)
                            .is_some_and(|c| matches!(c, b'?' | b'>' | b'<' | b'='));
                        if private {
                            j += 1;
                        }
                        let start = j;
                        while j < data.len() && !(0x40..=0x7e).contains(&data[j]) {
                            j += 1;
                        }
                        if j >= data.len() {
                            self.pending = data[i..].to_vec();
                            return;
                        }
                        let params: Vec<u16> = String::from_utf8_lossy(&data[start..j])
                            .split([';', ':'])
                            .map(|s| s.parse().unwrap_or(0))
                            .collect();
                        self.csi(&params, private, data[j]);
                        i = j + 1;
                    } else if next == b']' {
                        // OSC: up to BEL or ST.
                        let mut j = i + 2;
                        while j < data.len()
                            && data[j] != 0x07
                            && !(data[j] == 0x1b && data.get(j + 1) == Some(&b'\\'))
                        {
                            j += 1;
                        }
                        if j >= data.len() {
                            self.pending = data[i..].to_vec();
                            return;
                        }
                        i = if data[j] == 0x07 { j + 1 } else { j + 2 };
                    } else {
                        // ESC 7, ESC 8, ESC = …: two bytes (charset ones three).
                        i += if matches!(next, b'(' | b')') { 3 } else { 2 };
                    }
                }
                b'\r' => {
                    self.col = 0;
                    i += 1;
                }
                b'\n' => {
                    self.row = (self.row + 1).min(self.rows - 1);
                    i += 1;
                }
                0x08 => {
                    self.col = self.col.saturating_sub(1);
                    i += 1;
                }
                0..=0x1f | 0x7f => i += 1,
                _ => {
                    let len = match b {
                        0xc0..=0xdf => 2,
                        0xe0..=0xef => 3,
                        0xf0..=0xf7 => 4,
                        _ => 1,
                    };
                    if i + len > data.len() {
                        self.pending = data[i..].to_vec();
                        return;
                    }
                    let c = std::str::from_utf8(&data[i..i + len])
                        .ok()
                        .and_then(|s| s.chars().next())
                        .unwrap_or('?');
                    self.put(c);
                    i += len;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_cursor_moves_and_partial_redraws() {
        let mut s = Screen::new(40, 5);
        s.feed(b"\x1b[?1049h\x1b[2J\x1b[2;3HLaptop anchovy\x1b[3;3HBob cab");
        s.feed(b"bage\x1b[0m");
        assert!(s.contains("Laptop anchovy"));
        assert!(s.contains("Bob cabbage"));
        // Only the changed cells: "anchovy" → "basil  ".
        s.feed(b"\x1b[2;10Hbasil  ");
        assert!(s.contains("Laptop basil"));
        assert!(!s.contains("anchovy"));
        s.feed("\x1b[4;1H\u{2713} done\x1b[K".as_bytes());
        assert!(s.lines()[3].starts_with("\u{2713} done"));
    }
}
