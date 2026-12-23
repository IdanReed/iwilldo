//! A child process on a pseudo-terminal (the real TUI): keys go in; the
//! output is kept raw (for the log) and played on a [`Screen`], and the
//! first time a watched text shows on the screen is recorded.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    os::fd::{FromRawFd, OwnedFd},
    process::{Child, Command},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use crate::screen::Screen;

struct Output {
    bytes: Vec<u8>,
    screen: Screen,
    /// Texts to watch for, and when each first showed (after it was
    /// added).
    watched: BTreeMap<String, Option<Instant>>,
}

pub struct Pty {
    pub child: Child,
    master: File,
    output: Arc<Mutex<Output>>,
}

impl Pty {
    /// Spawns `cmd` with a new pseudo-terminal of `cols` × `rows` as its
    /// stdin, stdout and stderr (crossterm reads the tty directly, so the
    /// child needs no controlling terminal).
    ///
    /// # Panics
    /// If the pty or the child can't be created.
    pub fn spawn(mut cmd: Command, cols: u16, rows: u16) -> Pty {
        let (mut master, mut slave) = (0, 0);
        let size = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty writes two fds into the out-params; the null
        // pointers mean no name and default termios.
        let rc = unsafe {
            libc::openpty(
                &raw mut master,
                &raw mut slave,
                std::ptr::null_mut(),
                std::ptr::null(),
                &raw const size,
            )
        };
        assert_eq!(rc, 0, "openpty: {}", std::io::Error::last_os_error());
        // SAFETY: both fds were just returned by openpty and are owned here.
        let (master, slave) = unsafe { (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        let slave = File::from(slave);
        cmd.stdin(slave.try_clone().expect("pty"))
            .stdout(slave.try_clone().expect("pty"))
            .stderr(slave);
        let child = cmd.spawn().expect("spawn the TUI");
        drop(cmd);
        let output = Arc::new(Mutex::new(Output {
            bytes: Vec::new(),
            screen: Screen::new(cols, rows),
            watched: BTreeMap::new(),
        }));
        let mut reader = master.try_clone().expect("pty");
        let sink = Arc::clone(&output);
        thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let now = Instant::now();
                let mut out = sink.lock().expect("pty output");
                out.bytes.extend_from_slice(&buf[..n]);
                out.screen.feed(&buf[..n]);
                let shown: Vec<String> = out
                    .watched
                    .iter()
                    .filter(|(text, at)| at.is_none() && out.screen.contains(text))
                    .map(|(text, _)| text.clone())
                    .collect();
                for text in shown {
                    out.watched.insert(text, Some(now));
                }
            }
        });
        Pty {
            child,
            master,
            output,
        }
    }

    /// A handle that reads the screen from another thread.
    pub fn reader(&self) -> PtyReader {
        PtyReader {
            output: Arc::clone(&self.output),
        }
    }

    /// Waits until the screen shows `text`.
    pub fn wait_for(&self, text: &str, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if self.reader().shows(text) {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Waits until the screen no longer shows `text`.
    pub fn wait_until_gone(&self, text: &str, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if !self.reader().shows(text) {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Types `bytes` as keys, a little apart (crossterm reads key by key).
    pub fn keys(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.master.write_all(&[*b]).expect("write to the pty");
            thread::sleep(Duration::from_millis(15));
        }
        thread::sleep(Duration::from_millis(150));
    }

    /// The Escape key on its own (crossterm needs a pause after it to tell
    /// it from the start of a sequence).
    pub fn escape(&mut self) {
        self.master.write_all(b"\x1b").expect("write to the pty");
        thread::sleep(Duration::from_millis(400));
    }

    /// The screen now, for failure messages.
    pub fn screen(&self) -> String {
        self.output
            .lock()
            .expect("pty output")
            .screen
            .lines()
            .iter()
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The whole raw output so far (for the log).
    pub fn dump(&self) -> Vec<u8> {
        self.output.lock().expect("pty output").bytes.clone()
    }
}

/// Reads a [`Pty`]'s screen.
#[derive(Clone)]
pub struct PtyReader {
    output: Arc<Mutex<Output>>,
}

impl PtyReader {
    pub fn shows(&self, text: &str) -> bool {
        self.output
            .lock()
            .expect("pty output")
            .screen
            .contains(text)
    }

    /// Records from now on when each of `texts` first shows.
    pub fn watch(&self, texts: &[String]) {
        let mut out = self.output.lock().expect("pty output");
        for text in texts {
            let now = out.screen.contains(text).then(Instant::now);
            out.watched.entry(text.clone()).or_insert(now);
        }
    }

    /// When a watched text first showed.
    pub fn seen_at(&self, text: &str) -> Option<Instant> {
        self.output
            .lock()
            .expect("pty output")
            .watched
            .get(text)
            .copied()
            .flatten()
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
