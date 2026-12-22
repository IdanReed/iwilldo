//! The TUI driven end to end without a terminal: [`App`] (keys → events)
//! on the real core and store ([`InlineRuntime`], one replica file), its
//! view models drawn by the real `ui::draw` into a `TestBackend`.

#![allow(dead_code)]

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use iwilldo_core::{
    Event, ViewModel,
    event::{NavEvent, PlatformKind, Source},
    view_model::{ListVm, RowVm},
};
use iwilldo_runtime::{
    Clock, InlineRuntime, ManualClock, Options, Profile, SessionStorage, dev::seed_local_space,
};

/// Wednesday 2026-12-16, 12:00 UTC.
pub const TODAY_NOON_MS: i64 = 1_797_422_400_000;
use iwilldo_tui::{Action, App, ui};
use ratatui::{Terminal, backend::TestBackend, layout::Rect};

/// A key from its config spelling: `j`, `ctrl-j`, `shift-o` (sent as the
/// capital, as terminals do), `enter`, `esc`, `space`, `tab`, `?`.
pub fn key(spec: &str) -> KeyEvent {
    let mut modifiers = KeyModifiers::NONE;
    let mut rest = spec;
    loop {
        if let Some(r) = rest.strip_prefix("ctrl-").filter(|r| !r.is_empty()) {
            modifiers |= KeyModifiers::CONTROL;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("alt-").filter(|r| !r.is_empty()) {
            modifiers |= KeyModifiers::ALT;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("shift-").filter(|r| !r.is_empty()) {
            modifiers |= KeyModifiers::SHIFT;
            rest = r;
        } else {
            break;
        }
    }
    let code = match rest {
        "enter" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "space" => KeyCode::Char(' '),
        "tab" => KeyCode::Tab,
        "backtab" => KeyCode::BackTab,
        "backspace" => KeyCode::Backspace,
        "delete" => KeyCode::Delete,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        f if f.len() > 1 && f.starts_with('f') => KeyCode::F(f[1..].parse().expect("F key")),
        c => {
            let mut chars = c.chars();
            let ch = chars.next().expect("a key");
            assert!(chars.next().is_none(), "unknown key {spec:?}");
            if modifiers.contains(KeyModifiers::SHIFT) && ch.is_ascii_lowercase() {
                KeyCode::Char(ch.to_ascii_uppercase())
            } else {
                KeyCode::Char(ch)
            }
        }
    };
    KeyEvent::new(code, modifiers)
}

/// One TUI process on a fresh replica holding one space.
pub struct Tui {
    pub app: App,
    pub rt: InlineRuntime,
    pub dir: tempfile::TempDir,
    /// Texts sent to the external editor; it answers with `editor_answer`.
    pub edited: Vec<String>,
    pub editor_answer: Option<String>,
}

pub fn options(replica: &std::path::Path) -> Options {
    let mut options = Options::new(Profile::at_replica(replica), PlatformKind::Tui);
    options.auth.storage = SessionStorage::memory(None);
    // As a release build (T1 builds release): no server override.
    options.debug = false;
    // A fixed day (Wednesday 16 December 2026, noon UTC), so the plan's
    // geometry doesn't depend on when the tests run.
    options.clock = Clock::Manual(ManualClock::new(TODAY_NOON_MS, 0));
    options
}

impl Tui {
    /// A replica with one space ("Personal") and these captures, opened by
    /// a new process (nothing focused), with `config` (`config.toml` text).
    pub fn open(captures: &[&str], config: &str) -> Tui {
        let dir = tempfile::tempdir().unwrap();
        let replica = dir.path().join("replica.db");
        seed_local_space(&replica, "Personal").unwrap();
        {
            let mut seeding = InlineRuntime::open(&options(&replica), |_| {});
            seeding.start_core();
            for text in captures {
                seeding.send(Event::Capture {
                    text: (*text).to_owned(),
                });
            }
        }
        let loaded = iwilldo_config::parse(config);
        assert_eq!(loaded.issues, [], "config");
        let mut rt = InlineRuntime::open(&options(&replica), |_| {});
        rt.start_core();
        let mut tui = Tui {
            app: App::new(loaded.config, Vec::new()),
            rt,
            dir,
            edited: Vec::new(),
            editor_answer: None,
        };
        tui.refresh();
        tui
    }

    /// Takes the core's view (and does what that asks).
    pub fn refresh(&mut self) {
        let actions = self.app.set_view(self.rt.view());
        self.perform(actions);
    }

    pub fn perform(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Send(event) => {
                    self.rt.send(event);
                    self.refresh();
                }
                Action::Quit => panic!("the app quit"),
                Action::ExternalEdit { text } => {
                    self.edited.push(text);
                    let answer = self.editor_answer.clone();
                    let next = self.app.external_done(answer);
                    self.perform(next);
                }
            }
        }
    }

    /// Sends an event directly (a gesture the TUI has no key for, a setup
    /// step).
    pub fn send(&mut self, event: Event) {
        self.rt.send(event);
        self.refresh();
    }

    /// Presses keys, separated by spaces (`"g t"`, `"ctrl-j j"`).
    pub fn keys(&mut self, keys: &str) {
        for k in keys.split(' ').filter(|k| !k.is_empty()) {
            self.press(key(k));
        }
    }

    pub fn press(&mut self, key: KeyEvent) {
        let actions = self.app.on_key(key);
        self.perform(actions);
    }

    /// A mouse event at a cell of a terminal with this area.
    pub fn mouse(&mut self, kind: MouseEventKind, x: u16, y: u16, area: Rect, now: Instant) {
        let event = MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        let actions = self.app.on_mouse(event, area, now);
        self.perform(actions);
    }

    /// Types text, one character at a time.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.press(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
    }

    pub fn vm(&self) -> &ViewModel {
        &self.app.vm
    }

    pub fn select(&mut self, source: Source) {
        self.send(Event::Nav(NavEvent::SelectSource { source }));
    }

    /// The screen at `width` × `height`.
    pub fn screen(&self, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| ui::draw(f, &self.app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Every list on screen: the selected source's, the stash column, the
    /// plan's overdue group and days, the detail's checklist.
    pub fn lists(&self) -> Vec<&ListVm> {
        let vm = self.vm();
        let mut out: Vec<&ListVm> = vm.sources.lists.iter().collect();
        out.extend(&vm.sources.stash);
        out.extend(&vm.plan.overdue);
        out.extend(vm.plan.days.iter().map(|d| &d.list));
        if let Some(d) = &vm.detail {
            out.push(&d.checklist);
        }
        out
    }

    /// A row (todo or done) with this title in any list.
    pub fn row(&self, title: &str) -> Option<&RowVm> {
        self.lists()
            .into_iter()
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .find(|r| r.title == title)
    }

    /// The titles of the source list called `title` (todo rows).
    pub fn list_titles(&self, title: &str) -> Vec<String> {
        self.vm()
            .sources
            .lists
            .iter()
            .find(|l| l.title == title)
            .map(|l| {
                l.rows
                    .iter()
                    .filter(|r| r.kind != iwilldo_core::view_model::RowKind::Placeholder)
                    .map(|r| r.title.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The focused row's title, anywhere (an overlay's rows first: they own
    /// the focus while open).
    pub fn focused(&self) -> Option<String> {
        let vm = self.vm();
        match &vm.overlay {
            Some(iwilldo_core::view_model::OverlayVm::Search { results, .. }) => {
                return results.iter().find(|r| r.focused).map(|r| r.title.clone());
            }
            Some(iwilldo_core::view_model::OverlayVm::Trash { rows, .. }) => {
                return rows.iter().find(|r| r.focused).map(|r| r.title.clone());
            }
            _ => {}
        }
        if let Some(e) = vm.sources.entries.iter().find(|e| e.focused) {
            return Some(e.title.clone());
        }
        self.lists()
            .into_iter()
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .find(|r| r.focused)
            .map(|r| r.title.clone())
    }

    /// Presses `step` until the focused row is `title` (at most 40 times).
    pub fn focus_by(&mut self, step: &str, title: &str) {
        for _ in 0..40 {
            if self.focused().as_deref() == Some(title) {
                return;
            }
            self.keys(step);
        }
        panic!("never focused {title:?}; focus is {:?}", self.focused());
    }

    /// Whether the focus is in the selected source's lists or the stash
    /// column.
    pub fn in_sources(&self) -> bool {
        let sources = &self.vm().sources;
        sources
            .lists
            .iter()
            .chain(&sources.stash)
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .any(|r| r.focused)
    }

    /// Whether the focus is on a tree entry.
    pub fn in_tree(&self) -> bool {
        self.vm().sources.entries.iter().any(|e| e.focused)
    }

    /// Into the left side's lists by keys: `j` (with nothing focused, the
    /// first move focuses the plan), then `h` until there.
    pub fn enter_sources(&mut self) {
        self.go_left("the sources", Tui::in_sources);
    }

    /// Into the tree by keys, as [`Tui::enter_sources`].
    pub fn enter_tree(&mut self) {
        self.go_left("the tree", Tui::in_tree);
    }

    fn go_left(&mut self, place: &str, there: fn(&Tui) -> bool) {
        if self.focused().is_none() {
            self.keys("j");
        }
        for _ in 0..12 {
            if there(self) {
                return;
            }
            self.keys("h");
        }
        panic!("never reached {place}; focus is {:?}", self.focused());
    }

    /// Focuses `title` in the current column, going down, then up.
    pub fn focus(&mut self, title: &str) {
        for step in ["j", "k"] {
            for _ in 0..30 {
                if self.focused().as_deref() == Some(title) {
                    return;
                }
                self.keys(step);
            }
        }
        panic!(
            "never focused {title:?}; focus is {:?} (input {:?}, editing {:?}, dialog {:?})",
            self.focused(),
            self.app.input,
            self.vm().editing,
            self.vm().dialog
        );
    }

    /// Creates a project with the keys (`o` on the Inbox entry), then goes
    /// back to the Inbox source with nothing focused.
    pub fn add_project(&mut self, name: &str) {
        self.keys("esc esc esc");
        self.enter_tree();
        self.focus_by("k", "Inbox");
        self.keys("o");
        self.type_text(name);
        self.keys("enter esc esc esc");
        assert!(
            self.vm().sources.entries.iter().any(|e| e.title == name),
            "{name} was created"
        );
        self.select(Source::Inbox);
    }

    /// Moves the settings (or welcome) cursor to the line containing
    /// `label`.
    pub fn settings_cursor(&mut self, label: &str) {
        let items = self.app.items().expect("settings or welcome");
        let acts: Vec<usize> = iwilldo_tui::settings::actionable(&items);
        let at = acts
            .iter()
            .position(|&i| {
                items[i]
                    .segs
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<String>()
                    .contains(label)
            })
            .unwrap_or_else(|| panic!("no line {label:?}: {items:?}"));
        self.app.cursor = 0;
        for _ in 0..at {
            self.keys("j");
        }
    }
}
