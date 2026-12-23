//! The `iwilldo` command line: no subcommand opens the TUI; `add`, `sync`,
//! `login`, `logout` and `status` run the same core on the profile's shared
//! replica without a screen (PLAN §1 "TUI", §5 "Quick capture").

use std::{
    io::{self, BufRead, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc,
    time::Duration,
};

use clap::{Parser, Subcommand, ValueEnum};
use iwilldo_config::Config;
use iwilldo_core::{
    Event, ViewModel,
    effects::PlatformOperation,
    event::{DialogEvent, NavEvent, PlatformKind, SettingsEvent},
    view_model::{AccountVm, DialogVm, OverlayVm, Phase, SettingsVm, SyncState},
};
use iwilldo_runtime::{Browser, Options, Profile, Runtime, Shell, paths::PROFILE_ENV};

use crate::{
    render::{self, Format, Scheme},
    term::{self, Mode},
};

#[derive(Parser, Debug)]
#[command(name = "iwilldo", version, about = "IWillDo: TUI and command line")]
pub struct Cli {
    /// Use this replica file instead of the profile's.
    #[arg(long, global = true, value_name = "PATH")]
    pub replica: Option<PathBuf>,
    /// Desktop profile (default: $IWILLDO_PROFILE, else config.toml's
    /// [defaults] profile, else "default").
    #[arg(long, global = true, value_name = "NAME")]
    pub profile: Option<String>,
    /// Config file (default: ~/.config/iwilldo/config.toml).
    #[arg(long, global = true, value_name = "PATH")]
    #[cfg_attr(
        windows,
        arg(help = "Config file (default: %APPDATA%\\iwilldo\\config.toml)")
    )]
    pub config: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Capture a task and exit once it's saved:
    /// `title @today|@tomorrow|@mon|@2026-12-24 #project[/section] !r|!g +stash`.
    /// With no text, a quick-add line with a live preview.
    Add {
        /// The capture (several words are joined with spaces).
        text: Vec<String>,
    },
    /// Sync with the server now, and say how it went.
    Sync,
    /// Sign in (opens your browser; the session is kept for every process
    /// of this profile).
    Login {
        /// Debug builds: the server to use (with --issuer).
        #[arg(long, value_name = "URL", requires = "issuer")]
        server: Option<String>,
        /// Debug builds: its OIDC issuer.
        #[arg(long, value_name = "URL", requires = "server")]
        issuer: Option<String>,
        /// Debug builds, tests: sign in without a browser as this user
        /// (dev-oidc).
        #[arg(long, hide = true, value_name = "USER")]
        headless: Option<String>,
    },
    /// Sign out. This device's copy of the data is wiped (unsynced changes
    /// are lost; you are asked first).
    Logout {
        /// Don't ask.
        #[arg(long, short)]
        yes: bool,
    },
    /// The account, server, changes waiting to sync, and the last sync.
    Status,
    /// List the commands, their keys in your keymap and what they do.
    Keys,
    /// Development tools (headless checks, local demos, screenshots).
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
    /// Draw a view model (JSON, e.g. a fixture) as the TUI would, to stdout.
    Render {
        file: PathBuf,
        #[arg(long, default_value_t = 160)]
        width: u16,
        #[arg(long, default_value_t = 45)]
        height: u16,
        #[arg(long, value_enum, default_value_t = RenderFormat::Text)]
        format: RenderFormat,
        #[arg(long, value_enum, default_value_t = RenderScheme::Dark)]
        scheme: RenderScheme,
        /// Text typed into the open field (a view model doesn't have it).
        #[arg(long, value_name = "TEXT")]
        typed: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum RenderFormat {
    Text,
    Ansi,
    Svg,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum RenderScheme {
    Dark,
    Light,
}

/// Why a command that needs an account stops.
pub const NOT_SIGNED_IN: &str = "not signed in (iwilldo login)";

/// How long `iwilldo add` waits for the core's verdict.
pub const ADD_TIMEOUT: Duration = Duration::from_secs(30);

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    let (config, notices) = iwilldo_config::load_or_default(cli.config.as_deref());
    // `--profile`, else IWILLDO_PROFILE (the runtime reads it), else the
    // config's default.
    let env_set = std::env::var(PROFILE_ENV).is_ok_and(|p| !p.is_empty());
    let profile_name = cli.profile.clone().or_else(|| {
        (!env_set)
            .then(|| config.defaults.profile.clone())
            .flatten()
    });
    let profile = match Profile::resolve(cli.replica.as_deref(), profile_name.as_deref()) {
        Ok(profile) => profile,
        Err(e) => {
            eprintln!("iwilldo: {e}");
            return ExitCode::from(2);
        }
    };
    let quiet_notices = |notices: &[String]| {
        for notice in notices {
            eprintln!("{notice}");
        }
    };
    let result = match cli.command {
        Some(Command::Add { text }) if text.is_empty() => {
            match term::run(&profile, config, notices, Mode::Capture) {
                Ok(true) => Ok(()),
                Ok(false) => Err("cancelled".to_owned()),
                Err(e) => Err(e),
            }
        }
        Some(Command::Add { text }) => add(&profile, text.join(" ")),
        Some(Command::Sync) => {
            quiet_notices(&notices);
            sync(&profile, &config)
        }
        Some(Command::Login {
            server,
            issuer,
            headless,
        }) => {
            quiet_notices(&notices);
            login(&profile, &config, server.zip(issuer), headless)
        }
        Some(Command::Logout { yes }) => {
            quiet_notices(&notices);
            logout(&profile, &config, yes)
        }
        Some(Command::Status) => {
            quiet_notices(&notices);
            status(&profile, &config)
        }
        Some(Command::Keys) => {
            quiet_notices(&notices);
            keys(&config);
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
        Some(Command::Dev(Dev::Render {
            file,
            width,
            height,
            format,
            scheme,
            typed,
        })) => {
            let size = (width, height);
            render_file(&file, config, size, format, scheme, typed.as_deref())
        }
        None => term::run(&profile, config, notices, Mode::Full).map(|_| ()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("iwilldo: {e}");
            ExitCode::FAILURE
        }
    }
}

fn render_file(
    file: &Path,
    config: Config,
    (width, height): (u16, u16),
    format: RenderFormat,
    scheme: RenderScheme,
    typed: Option<&str>,
) -> Result<(), String> {
    let json = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let vm: ViewModel =
        serde_json::from_str(&json).map_err(|e| format!("{}: {e}", file.display()))?;
    let format = match format {
        RenderFormat::Text => Format::Text,
        RenderFormat::Ansi => Format::Ansi,
        RenderFormat::Svg => Format::Svg,
    };
    let scheme = match scheme {
        RenderScheme::Dark => Scheme::Dark,
        RenderScheme::Light => Scheme::Light,
    };
    let buffer = render::typed_buffer(vm, typed, config, scheme, width, height);
    print!("{}", render::write(&buffer, format, scheme));
    Ok(())
}

enum AddMsg {
    /// The core has loaded the replica.
    Ready,
    /// It has, and there is no account and no space to add to.
    SignedOut,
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
            let _ = self.tx.send(if vm.phase == Phase::Welcome {
                AddMsg::SignedOut
            } else {
                AddMsg::Ready
            });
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
            Ok(AddMsg::SignedOut) => return Err(NOT_SIGNED_IN.to_owned()),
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

/// A screenless process on the profile's replica, started and settled
/// (the replica and the session loaded, a first sync done if signed in).
fn headless(
    profile: &Profile,
    config: &Config,
    browser: Option<Browser>,
) -> Result<Runtime, String> {
    let mut options = Options::new(profile.clone(), PlatformKind::Tui);
    options.watch = false;
    options.auth.browser = browser.unwrap_or_else(|| {
        term::browser(|notice| {
            eprintln!("{notice}");
        })
    });
    let debug = options.debug;
    let runtime = Runtime::start(options, |_| {}).map_err(|e| e.to_string())?;
    if let Some(e) = runtime.replica_error() {
        return Err(e.to_owned());
    }
    runtime.start_core();
    if let (Some(server), true) = (&config.defaults.server, debug) {
        runtime.send(Event::Settings(SettingsEvent::SetServer {
            url: server.url.clone(),
            issuer: server.issuer.clone(),
        }));
    }
    runtime.flush();
    Ok(runtime)
}

/// The settings view model (opening the overlay): the members, and why a
/// sign-in failed.
fn settings(runtime: &Runtime) -> Option<SettingsVm> {
    runtime.send(Event::Nav(NavEvent::OpenSettings));
    match runtime.view().overlay {
        Some(OverlayVm::Settings(s)) => Some(s),
        _ => None,
    }
}

fn account_line(account: &AccountVm) -> String {
    match account {
        AccountVm::SignedOut => "signed out".to_owned(),
        AccountVm::SigningIn => "signing in…".to_owned(),
        AccountVm::SignedIn { name, email, .. } => format!("{name} <{email}>"),
    }
}

/// The account, when signed in.
fn signed_in(runtime: &Runtime) -> Option<AccountVm> {
    let account = runtime.view().account.account;
    matches!(account, AccountVm::SignedIn { .. }).then_some(account)
}

/// `iwilldo sync`: one round now; fails when signed out, offline or
/// refused.
fn sync(profile: &Profile, config: &Config) -> Result<(), String> {
    let runtime = headless(profile, config, None)?;
    if signed_in(&runtime).is_none() {
        return Err(NOT_SIGNED_IN.to_owned());
    }
    runtime.send(Event::Settings(SettingsEvent::SyncNow));
    runtime.flush();
    let vm = runtime.view();
    match vm.sync.state {
        SyncState::Idle => {
            println!("{}", vm.sync.label);
            Ok(())
        }
        _ => Err(vm.sync.label),
    }
}

/// `iwilldo login`: the browser flow on a loopback redirect, then a first
/// sync.
fn login(
    profile: &Profile,
    config: &Config,
    server: Option<(String, String)>,
    headless_user: Option<String>,
) -> Result<(), String> {
    let debug_only =
        |what: &str| format!("{what} works in debug builds only (or with IWILLDO_DEBUG=1)");
    let probe = Options::new(profile.clone(), PlatformKind::Tui);
    let browser = match headless_user {
        Some(_) if !probe.debug => return Err(debug_only("--headless")),
        Some(user) => Some(Browser::Headless { login_hint: user }),
        None => None,
    };
    if server.is_some() && !probe.debug {
        return Err(debug_only("--server"));
    }
    let runtime = headless(profile, config, browser)?;
    if let Some(account) = signed_in(&runtime) {
        println!("Already signed in as {}", account_line(&account));
        return Ok(());
    }
    if let Some((url, issuer)) = server {
        runtime.send(Event::Settings(SettingsEvent::SetServer { url, issuer }));
    }
    runtime.send(Event::Settings(SettingsEvent::SignIn));
    runtime.flush();
    if let Some(account) = signed_in(&runtime) {
        println!("Signed in as {}", account_line(&account));
        println!("{}", runtime.view().sync.label);
        return Ok(());
    }
    Err(settings(&runtime)
        .and_then(|s| s.error)
        .unwrap_or_else(|| "sign-in didn't finish".to_owned()))
}

/// `iwilldo logout`: the core's confirmation (it counts the unsynced
/// changes), answered on the terminal unless `--yes`.
fn logout(profile: &Profile, config: &Config, yes: bool) -> Result<(), String> {
    let runtime = headless(profile, config, None)?;
    if signed_in(&runtime).is_none() {
        println!("Not signed in");
        return Ok(());
    }
    runtime.send(Event::Settings(SettingsEvent::SignOut));
    let vm = runtime.view();
    let Some(DialogVm::Confirm { message, .. }) = vm.dialog else {
        return Err("sign-out didn't ask for confirmation".to_owned());
    };
    let go = yes || {
        eprint!("{message} Sign out? [y/N] ");
        let _ = io::stderr().flush();
        let mut answer = String::new();
        let _ = io::stdin().lock().read_line(&mut answer);
        matches!(answer.trim(), "y" | "Y" | "yes")
    };
    if !go {
        runtime.send(Event::Dialog(DialogEvent::Cancel));
        return Err("not signed out".to_owned());
    }
    runtime.send(Event::Dialog(DialogEvent::Confirm));
    runtime.flush();
    runtime.flush_store();
    if signed_in(&runtime).is_some() {
        return Err("still signed in".to_owned());
    }
    println!("Signed out");
    Ok(())
}

/// `iwilldo status`: account, server, space, changes waiting, last sync.
fn status(profile: &Profile, config: &Config) -> Result<(), String> {
    let runtime = headless(profile, config, None)?;
    let vm = runtime.view();
    let settings = settings(&runtime);
    let row = |k: &str, v: &str| println!("{k:<9} {v}");
    row("Account", &account_line(&vm.account.account));
    row("Server", &vm.account.server_url);
    if let Some(space) = &vm.space {
        let mut line = space.name.clone();
        if let Some(members) = settings.as_ref().and_then(|s| s.space.as_ref()) {
            let n = members.members.len();
            line.push_str(&format!(" ({n} member{})", if n == 1 { "" } else { "s" }));
        }
        row("Space", &line);
    }
    let pending = match vm.sync.pending {
        0 => "nothing waiting to sync".to_owned(),
        1 => "1 change waiting to sync".to_owned(),
        n => format!("{n} changes waiting to sync"),
    };
    row("Pending", &pending);
    row("Sync", &vm.sync.label);
    row("Replica", &profile.replica.display().to_string());
    Ok(())
}

/// `iwilldo keys`: the keymap as a table.
fn keys(config: &Config) {
    for entry in config.keymap.help() {
        println!(
            "{:<22} {:<20} {}",
            entry.name,
            entry.keys.join(" / "),
            entry.doc
        );
    }
}
