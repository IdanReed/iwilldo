//! The `iwilldo` command line: no subcommand opens the TUI; `iwilldo add`
//! captures a task through the same runtime and exits once it's written.

use std::{
    io,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc,
    thread,
};

use clap::{Parser, Subcommand, ValueEnum};
use crossterm::{
    event::{
        self, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
        PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::supports_keyboard_enhancement,
};
use iwilldo_runtime::Runtime;
use iwilldo_spike_core::{Event, ListId, ViewModel};

use crate::{
    app::{Action, App},
    ui,
};

#[derive(Parser, Debug)]
#[command(name = "iwilldo", version, about = "IWillDo: TUI and command line")]
pub struct Cli {
    /// Use this replica file instead of the profile's.
    #[arg(long, global = true, value_name = "PATH")]
    pub replica: Option<PathBuf>,
    /// Desktop profile (default: $IWILLDO_PROFILE, else "default").
    #[arg(long, global = true, value_name = "NAME")]
    pub profile: Option<String>,
    /// Config file (default: ~/.config/iwilldo/config.toml).
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Add a task and exit once it's written.
    Add {
        /// The title (several words are joined with spaces).
        #[arg(required = true, num_args = 1..)]
        title: Vec<String>,
        /// The list to add to.
        #[arg(long, value_enum, default_value_t = ListArg::Inbox)]
        list: ListArg,
    },
}

#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum ListArg {
    Inbox,
    Today,
}

impl From<ListArg> for ListId {
    fn from(list: ListArg) -> ListId {
        match list {
            ListArg::Inbox => ListId::Inbox,
            ListArg::Today => ListId::Today,
        }
    }
}

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    let replica =
        match iwilldo_runtime::replica_path(cli.replica.as_deref(), cli.profile.as_deref()) {
            Ok(path) => path,
            Err(e) => {
                eprintln!("iwilldo: {e}");
                return ExitCode::from(2);
            }
        };
    let result = match cli.command {
        Some(Command::Add { title, list }) => add(&replica, list.into(), title.join(" ")),
        None => tui(&replica, cli.config.as_deref()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("iwilldo: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `iwilldo add`: Start + Add through the runtime, then wait for the write.
fn add(replica: &Path, list: ListId, title: String) -> Result<(), String> {
    let runtime = Runtime::start(replica, |_| {}).map_err(|e| e.to_string())?;
    runtime.start_core();
    runtime.send(Event::Add { list, title });
    runtime.flush();
    match runtime.view().error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

enum UiMsg {
    Render(ViewModel),
    Term(event::Event),
}

fn tui(replica: &Path, config: Option<&Path>) -> Result<(), String> {
    let mut notices = Vec::new();
    let keymap = match config
        .map(Path::to_path_buf)
        .or_else(iwilldo_config::default_path)
    {
        Some(path) => {
            let loaded = iwilldo_config::load(&path);
            notices.extend(
                loaded
                    .issues
                    .iter()
                    .map(|i| format!("{}: {i}", path.display())),
            );
            loaded.config.keymap
        }
        None => iwilldo_config::Keymap::default(),
    };

    let (tx, rx) = mpsc::channel();
    let render_tx = tx.clone();
    let runtime = Runtime::start(replica, move |vm| {
        let _ = render_tx.send(UiMsg::Render(vm));
    })
    .map_err(|e| e.to_string())?;
    if let Some(degraded) = runtime.watcher_degraded() {
        notices.push(degraded.to_owned());
    }
    runtime.start_core();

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
    let mut app = App::new(keymap, notices);
    let result = event_loop(&mut terminal, &rx, &runtime, &mut app);
    if enhanced {
        let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
    }
    ratatui::restore();
    runtime.flush();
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
                UiMsg::Render(vm) => app.vm = vm,
                UiMsg::Term(event::Event::Key(key)) if key.kind != KeyEventKind::Release => {
                    for action in app.on_key(key) {
                        match action {
                            Action::Send(event) => runtime.send(event),
                            Action::Quit => return Ok(()),
                        }
                    }
                }
                UiMsg::Term(_) => {}
            }
        }
    }
}
