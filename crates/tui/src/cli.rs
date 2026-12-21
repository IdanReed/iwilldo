//! The `iwilldo` command line: no subcommand opens the TUI; `iwilldo add`
//! captures a task (PLAN §5 quick-capture syntax) through the same runtime
//! and exits once it is in the replica.

use std::{io, path::Path, process::ExitCode, sync::mpsc, thread, time::Duration};

use clap::{Parser, Subcommand};
use crossterm::{
    event::{
        self, DisableFocusChange, EnableFocusChange, KeyEventKind, KeyboardEnhancementFlags,
        PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::supports_keyboard_enhancement,
};
use iwilldo_core::{
    Event, ViewModel,
    effects::PlatformOperation,
    event::{AppEvent, PlatformKind},
    view_model::Phase,
};
use iwilldo_runtime::{Options, Profile, Runtime, Shell};

use crate::{
    app::{Action, App},
    ui,
};

#[derive(Parser, Debug)]
#[command(name = "iwilldo", version, about = "IWillDo: TUI and command line")]
pub struct Cli {
    /// Use this replica file instead of the profile's.
    #[arg(long, global = true, value_name = "PATH")]
    pub replica: Option<std::path::PathBuf>,
    /// Desktop profile (default: $IWILLDO_PROFILE, else "default").
    #[arg(long, global = true, value_name = "NAME")]
    pub profile: Option<String>,
    /// Config file (default: ~/.config/iwilldo/config.toml).
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<std::path::PathBuf>,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Capture a task and exit once it's saved:
    /// `title @today|@tomorrow|@mon|@2026-12-24 #project[/section] !r|!g +stash`.
    Add {
        /// The capture (several words are joined with spaces).
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
    },
    /// List the commands, their keys in your keymap and what they do.
    Keys,
    /// Development tools (headless checks, local demos).
    #[command(hide = true, subcommand)]
    Dev(Dev),
}

#[derive(Subcommand, Debug)]
pub enum Dev {
    /// Give the replica a space without a server (what a first sync does).
    SeedSpace {
        #[arg(default_value = "Personal")]
        name: String,
    },
    /// Print the replica's tasks: title, day, day position, done, stashed,
    /// trashed (tab-separated), by day.
    Tasks,
}

/// How long `iwilldo add` waits for the core's verdict.
pub const ADD_TIMEOUT: Duration = Duration::from_secs(30);

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    let profile = match Profile::resolve(cli.replica.as_deref(), cli.profile.as_deref()) {
        Ok(profile) => profile,
        Err(e) => {
            eprintln!("iwilldo: {e}");
            return ExitCode::from(2);
        }
    };
    let result = match cli.command {
        Some(Command::Add { text }) => add(&profile, text.join(" ")),
        Some(Command::Keys) => {
            keys(cli.config.as_deref());
            Ok(())
        }
        Some(Command::Dev(Dev::SeedSpace { name })) => {
            iwilldo_runtime::dev::seed_local_space(&profile.replica, &name).map(|_| ())
        }
        Some(Command::Dev(Dev::Tasks)) => {
            iwilldo_runtime::dev::tasks(&profile.replica).map(|tasks| {
                for t in tasks {
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{}",
                        t.title,
                        t.day,
                        t.day_key,
                        u8::from(t.done),
                        u8::from(t.stashed),
                        u8::from(t.trashed)
                    );
                }
            })
        }
        None => tui(&profile, cli.config.as_deref()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("iwilldo: {e}");
            ExitCode::FAILURE
        }
    }
}

enum AddMsg {
    /// The core has loaded the replica.
    Ready,
    Saved,
    Idle,
}

/// `iwilldo add`'s shell: a capture-only core says it is done with
/// `CloseWindow`.
struct AddShell {
    tx: mpsc::Sender<AddMsg>,
    ready: bool,
}

impl Shell for AddShell {
    fn render(&mut self, vm: ViewModel) {
        if !self.ready && vm.phase != Phase::Loading {
            self.ready = true;
            let _ = self.tx.send(AddMsg::Ready);
        }
    }

    fn platform(&mut self, operation: &PlatformOperation) -> bool {
        if *operation == PlatformOperation::CloseWindow {
            let _ = self.tx.send(AddMsg::Saved);
            return true;
        }
        // No clipboard, browser or event stream for a one-shot capture.
        true
    }
}

/// `iwilldo add`: `Start`, then `Capture` once the replica is loaded, in a
/// capture-only process; success is the core's `CloseWindow`, then the
/// write is flushed to the replica (a running TUI or GUI sees it within a
/// second). It doesn't wait for the network.
fn add(profile: &Profile, text: String) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let mut options = Options::new(profile.clone(), PlatformKind::Tui);
    options.capture_only = true;
    options.watch = false;
    let shell = AddShell {
        tx: tx.clone(),
        ready: false,
    };
    let runtime = Runtime::start(options, shell).map_err(|e| e.to_string())?;
    if let Some(e) = runtime.replica_error() {
        return Err(e.to_owned());
    }
    runtime.start_core();
    let mut text = Some(text);
    let saved = loop {
        match rx.recv_timeout(ADD_TIMEOUT) {
            Ok(AddMsg::Ready) => {
                if let Some(text) = text.take() {
                    runtime.send(Event::Capture { text });
                    // The verdict: saved, or everything settled without it.
                    let tx = tx.clone();
                    runtime.when_idle(move || {
                        let _ = tx.send(AddMsg::Idle);
                    });
                }
            }
            Ok(AddMsg::Saved) => break true,
            Ok(AddMsg::Idle) | Err(_) => break false,
        }
    };
    runtime.flush_store();
    if saved {
        return Ok(());
    }
    let vm = runtime.view();
    let reason = vm
        .editing
        .and_then(|e| e.error)
        .or(vm.toast.map(|t| t.message))
        .unwrap_or_else(|| "the task wasn't saved".to_owned());
    Err(reason)
}

/// `iwilldo keys`: the keymap as a table.
fn keys(config: Option<&Path>) {
    let (config, notices) = iwilldo_config::load_or_default(config);
    for notice in notices {
        eprintln!("{notice}");
    }
    for entry in config.keymap.help() {
        println!(
            "{:<22} {:<20} {}",
            entry.name,
            entry.keys.join(" / "),
            entry.doc
        );
    }
}

enum UiMsg {
    Render(Box<ViewModel>),
    Term(event::Event),
}

fn tui(profile: &Profile, config: Option<&Path>) -> Result<(), String> {
    let (config, mut notices) = iwilldo_config::load_or_default(config);
    let (tx, rx) = mpsc::channel();
    let render_tx = tx.clone();
    let runtime = Runtime::start(
        Options::new(profile.clone(), PlatformKind::Tui),
        move |vm| {
            let _ = render_tx.send(UiMsg::Render(Box::new(vm)));
        },
    )
    .map_err(|e| e.to_string())?;
    if let Some(e) = runtime.replica_error() {
        notices.push(format!("replica: {e}"));
    }
    if let Some(degraded) = runtime.watcher_degraded() {
        notices.push(degraded.to_owned());
    }
    runtime.start_core();
    runtime.send(Event::App(AppEvent::Foreground));

    let mut terminal = ratatui::init();
    // Disambiguated keys (kitty protocol) where the terminal supports it:
    // Ctrl-h/j and friends then never alias Backspace/Enter. This query
    // reads the terminal, so it must run before the input thread takes
    // crossterm's reader.
    let enhanced = supports_keyboard_enhancement().unwrap_or(false)
        && execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )
        .is_ok();
    let _ = execute!(io::stdout(), EnableFocusChange);

    // Terminal input on its own thread, into the same channel as renders, so
    // the loop wakes for either.
    let input = thread::Builder::new()
        .name("iwilldo-input".into())
        .spawn(move || {
            while let Ok(ev) = event::read() {
                if tx.send(UiMsg::Term(ev)).is_err() {
                    break;
                }
            }
        });
    if let Err(e) = input {
        ratatui::restore();
        return Err(e.to_string());
    }
    let mut app = App::new(config, notices);
    let result = event_loop(&mut terminal, &rx, &runtime, &mut app);
    let _ = execute!(io::stdout(), DisableFocusChange);
    if enhanced {
        let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
    }
    ratatui::restore();
    runtime.flush_store();
    result.map_err(|e| e.to_string())
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    rx: &mpsc::Receiver<UiMsg>,
    runtime: &Runtime,
    app: &mut App,
) -> io::Result<()> {
    loop {
        terminal.draw(|frame| ui::draw(frame, app))?;
        let Ok(first) = rx.recv() else {
            return Ok(());
        };
        for msg in std::iter::once(first).chain(rx.try_iter()) {
            match msg {
                UiMsg::Render(vm) => app.set_view(*vm),
                UiMsg::Term(event::Event::Key(key)) if key.kind != KeyEventKind::Release => {
                    for action in app.on_key(key) {
                        match action {
                            Action::Send(event) => runtime.send(event),
                            Action::Quit => return Ok(()),
                        }
                    }
                }
                UiMsg::Term(event::Event::FocusGained) => {
                    runtime.send(Event::App(AppEvent::Foreground));
                }
                UiMsg::Term(event::Event::FocusLost) => {
                    runtime.send(Event::App(AppEvent::Background));
                }
                UiMsg::Term(_) => {}
            }
        }
    }
}
