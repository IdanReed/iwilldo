//! The interactive terminal: the runtime's renders and the terminal's
//! input meet in one channel; keys go through [`App`]; the external editor
//! gets the terminal while it runs. Used by the TUI and by `iwilldo add`
//! without text (a quick-add window: the capture line and its preview).

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use crossterm::{
    Command,
    event::{
        self, DisableBracketedPaste, DisableFocusChange, EnableBracketedPaste, EnableFocusChange,
        KeyCode, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
        PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{
        EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
        supports_keyboard_enhancement,
    },
};
use iwilldo_config::Config;
use iwilldo_core::{
    Event, ViewModel,
    effects::PlatformOperation,
    event::{AppEvent, PlatformKind, SettingsEvent},
    view_model::Phase,
};
use iwilldo_runtime::{Browser, Options, Profile, Runtime, Shell, auth::xdg_open};

use crate::{
    app::{Action, App},
    cli::{ADD_TIMEOUT, NOT_SIGNED_IN},
    external, terminal_colors, ui,
};

enum UiMsg {
    Render(Box<ViewModel>),
    Term(event::Event),
    Notice(String),
    /// A capture-only process saved its capture.
    Closed,
}

/// Which interactive screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The TUI.
    Full,
    /// `iwilldo add` with no text: the quick-add line, then exit.
    Capture,
}

/// Forwards renders, and (capture-only) the core's "saved".
struct TermShell {
    tx: mpsc::Sender<UiMsg>,
}

impl Shell for TermShell {
    fn render(&mut self, view: ViewModel) {
        let _ = self.tx.send(UiMsg::Render(Box::new(view)));
    }

    fn platform(&mut self, operation: &PlatformOperation) -> bool {
        if *operation == PlatformOperation::CloseWindow {
            let _ = self.tx.send(UiMsg::Closed);
            return true;
        }
        false
    }
}

/// The browser for sign-in: `xdg-open`, and the URL on screen in case no
/// browser opens.
pub fn browser(notify: impl Fn(String) + Send + Sync + 'static) -> Browser {
    Browser::Custom(Arc::new(move |url: &str| {
        notify(format!("Sign in in your browser (if none opened: {url})"));
        let _ = xdg_open(url);
        Ok(())
    }))
}

/// Reports the mouse's buttons, its wheel and drags. crossterm's own
/// command also asks for every movement, which would wake the loop (and
/// redraw) all the time.
struct EnableMouse;

impl Command for EnableMouse {
    fn write_ansi(&self, f: &mut impl std::fmt::Write) -> std::fmt::Result {
        f.write_str("\x1b[?1002h\x1b[?1006h")
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> io::Result<()> {
        event::EnableMouseCapture.execute_winapi()
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        event::EnableMouseCapture.is_ansi_code_supported()
    }
}

struct DisableMouse;

impl Command for DisableMouse {
    fn write_ansi(&self, f: &mut impl std::fmt::Write) -> std::fmt::Result {
        f.write_str("\x1b[?1006l\x1b[?1002l")
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> io::Result<()> {
        event::DisableMouseCapture.execute_winapi()
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        event::DisableMouseCapture.is_ansi_code_supported()
    }
}

/// A panic must not leave the shell with the mouse on: ratatui's own hook
/// restores the rest and then calls this one.
fn release_mouse_on_panic() {
    let next = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), DisableMouse);
        next(info);
    }));
}

/// The terminal's modes, on and off.
struct Modes {
    enhanced: bool,
    mouse: bool,
}

impl Modes {
    /// `enhance`: ask for disambiguated keys (kitty protocol), so Ctrl-h/j
    /// never alias Backspace/Enter. Whether the terminal supports it is
    /// asked once, before the input thread starts reading. `mouse`: take the
    /// mouse, for the divider.
    fn on(enhance: bool, mouse: bool) -> Modes {
        let enhanced = enhance
            && execute!(
                io::stdout(),
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )
            .is_ok();
        let _ = execute!(io::stdout(), EnableFocusChange, EnableBracketedPaste);
        if mouse {
            let _ = execute!(io::stdout(), EnableMouse);
        }
        Modes { enhanced, mouse }
    }

    fn off(&self) {
        if self.mouse {
            let _ = execute!(io::stdout(), DisableMouse);
        }
        let _ = execute!(io::stdout(), DisableFocusChange, DisableBracketedPaste);
        if self.enhanced {
            let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
        }
    }
}

/// Reads terminal input on its own thread (so renders and keys wake the
/// same loop), and stops reading while the external editor has the
/// terminal.
struct InputThread {
    paused: Arc<AtomicBool>,
    idle: Arc<AtomicBool>,
}

impl InputThread {
    fn start(tx: mpsc::Sender<UiMsg>) -> io::Result<InputThread> {
        let paused = Arc::new(AtomicBool::new(false));
        let idle = Arc::new(AtomicBool::new(false));
        let (p, i) = (Arc::clone(&paused), Arc::clone(&idle));
        thread::Builder::new()
            .name("iwilldo-input".into())
            .spawn(move || {
                loop {
                    if p.load(Ordering::SeqCst) {
                        i.store(true, Ordering::SeqCst);
                        thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    i.store(false, Ordering::SeqCst);
                    match event::poll(Duration::from_millis(30)) {
                        Ok(true) => match event::read() {
                            Ok(ev) => {
                                if tx.send(UiMsg::Term(ev)).is_err() {
                                    return;
                                }
                            }
                            Err(_) => return,
                        },
                        Ok(false) => {}
                        Err(_) => return,
                    }
                }
            })?;
        Ok(InputThread { paused, idle })
    }

    fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        while !self.idle.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }
}

/// Runs the interactive screen until quit. `Ok(true)`: a capture window
/// saved its capture (the TUI always answers true).
pub fn run(
    profile: &Profile,
    config: Config,
    mut notices: Vec<String>,
    mode: Mode,
) -> Result<bool, String> {
    let (tx, rx) = mpsc::channel();
    let mut options = Options::new(profile.clone(), PlatformKind::Tui);
    let notice_tx = tx.clone();
    options.auth.browser = browser(move |n| {
        let _ = notice_tx.send(UiMsg::Notice(n));
    });
    if mode == Mode::Capture {
        options.capture_only = true;
        options.watch = false;
    }
    // The core's `System` theme follows the terminal's background.
    let truecolor = terminal_colors::truecolor() && !config.theme.terminal_colors;
    if truecolor {
        options.system_dark = terminal_colors::dark_background();
    }
    let debug = options.debug;
    let runtime =
        Runtime::start(options, TermShell { tx: tx.clone() }).map_err(|e| e.to_string())?;
    if let Some(e) = runtime.replica_error() {
        notices.push(format!("replica: {e}"));
    }
    if let Some(degraded) = runtime.watcher_degraded() {
        notices.push(degraded.to_owned());
    }
    runtime.start_core();
    match (&config.defaults.server, debug) {
        (Some(server), true) => runtime.send(Event::Settings(SettingsEvent::SetServer {
            url: server.url.clone(),
            issuer: server.issuer.clone(),
        })),
        (Some(_), false) => notices.push(
            "config.toml: defaults.server_url and issuer apply to debug builds only (ignored)"
                .to_owned(),
        ),
        (None, _) => {}
    }
    runtime.send(Event::App(AppEvent::Foreground));

    // Nothing to add to: said on the command line, before anyone types.
    let mut early = Vec::new();
    if mode == Mode::Capture && runtime.replica_error().is_none() {
        let deadline = Instant::now() + ADD_TIMEOUT;
        while let Ok(msg) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            let phase = match &msg {
                UiMsg::Render(vm) => vm.phase,
                _ => Phase::Loading,
            };
            if phase == Phase::Welcome {
                return Err(NOT_SIGNED_IN.to_owned());
            }
            early.push(msg);
            if phase != Phase::Loading {
                break;
            }
        }
    }

    let editor = external::editor_command(config.defaults.editor.as_deref());
    let mouse = mode == Mode::Full;
    if mouse {
        release_mouse_on_panic();
    }
    let mut terminal = ratatui::init();
    let modes = Modes::on(supports_keyboard_enhancement().unwrap_or(false), mouse);
    let input = match InputThread::start(tx) {
        Ok(input) => input,
        Err(e) => {
            modes.off();
            ratatui::restore();
            return Err(e.to_string());
        }
    };
    let mut app = App::new(config, notices);
    app.debug = debug;
    app.truecolor = truecolor;
    let mut looped = Looped {
        terminal: &mut terminal,
        rx: &rx,
        early,
        runtime: &runtime,
        input: &input,
        modes,
        editor,
        mode,
    };
    let result = looped.run(&mut app);
    looped.modes.off();
    ratatui::restore();
    runtime.flush_store();
    result.map_err(|e| e.to_string())
}

struct Looped<'a> {
    terminal: &'a mut ratatui::DefaultTerminal,
    rx: &'a mpsc::Receiver<UiMsg>,
    /// What came before the screen was up.
    early: Vec<UiMsg>,
    runtime: &'a Runtime,
    input: &'a InputThread,
    modes: Modes,
    editor: String,
    mode: Mode,
}

/// What the loop does after a batch of actions.
enum Next {
    Go,
    Quit,
}

impl Looped<'_> {
    fn run(&mut self, app: &mut App) -> io::Result<bool> {
        loop {
            self.terminal.draw(|frame| ui::draw(frame, app))?;
            let mut messages = std::mem::take(&mut self.early);
            if messages.is_empty() {
                let Ok(first) = self.rx.recv() else {
                    return Ok(true);
                };
                messages.push(first);
            }
            messages.extend(self.rx.try_iter());
            for msg in messages {
                let actions = match msg {
                    UiMsg::Render(vm) => app.set_view(*vm),
                    UiMsg::Term(event::Event::Key(key)) if key.kind != KeyEventKind::Release => {
                        if self.mode == Mode::Capture && key.code == KeyCode::Esc {
                            return Ok(false);
                        }
                        app.on_key(key)
                    }
                    UiMsg::Term(event::Event::Mouse(mouse)) => {
                        let size = self.terminal.size()?;
                        app.on_mouse(mouse, size.into(), Instant::now())
                    }
                    UiMsg::Term(event::Event::Paste(text)) => app.on_paste(&text),
                    UiMsg::Term(event::Event::FocusGained) => {
                        vec![Action::Send(Event::App(AppEvent::Foreground))]
                    }
                    UiMsg::Term(event::Event::FocusLost) => {
                        vec![Action::Send(Event::App(AppEvent::Background))]
                    }
                    UiMsg::Term(_) => Vec::new(),
                    UiMsg::Notice(n) => {
                        app.notices.push(n);
                        Vec::new()
                    }
                    UiMsg::Closed => return Ok(true),
                };
                if let Next::Quit = self.perform(app, actions)? {
                    return Ok(self.mode == Mode::Full);
                }
            }
        }
    }

    fn perform(&mut self, app: &mut App, actions: Vec<Action>) -> io::Result<Next> {
        let mut queue: std::collections::VecDeque<Action> = actions.into();
        while let Some(action) = queue.pop_front() {
            match action {
                Action::Send(event) => self.runtime.send(event),
                Action::Quit => return Ok(Next::Quit),
                Action::ExternalEdit { text } => {
                    let editor = self.editor.clone();
                    let outcome = self.with_terminal_released(|| external::edit(&editor, &text))?;
                    match outcome {
                        Ok(external::Outcome::Saved(text)) => {
                            queue.extend(app.external_done(Some(text)));
                        }
                        Ok(external::Outcome::Unchanged) => queue.extend(app.external_done(None)),
                        Err(why) => app.external_failed(why),
                    }
                }
            }
        }
        Ok(Next::Go)
    }

    /// Hands the terminal to `f` (the editor) and takes it back.
    fn with_terminal_released<T>(&mut self, f: impl FnOnce() -> T) -> io::Result<T> {
        self.input.pause();
        self.modes.off();
        execute!(io::stdout(), LeaveAlternateScreen)?;
        disable_raw_mode()?;
        let out = f();
        enable_raw_mode()?;
        execute!(io::stdout(), EnterAlternateScreen)?;
        self.modes = Modes::on(self.modes.enhanced, self.modes.mouse);
        self.terminal.clear()?;
        self.input.resume();
        Ok(out)
    }
}
