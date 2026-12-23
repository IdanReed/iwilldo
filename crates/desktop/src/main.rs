// The Windows release build is a GUI program: no console window of its own.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::{ffi::OsString, path::PathBuf, process::ExitCode};

use clap::{Parser, ValueEnum};
use iwilldo_core::{event::PaletteName, palette};
use iwilldo_desktop::{Launch, Mode, Shot, startup};
use iwilldo_runtime::Profile;

#[derive(Parser, Debug)]
#[command(name = "iwilldo-desktop", version, about = "IWillDo: desktop app")]
struct Cli {
    /// Use this replica file instead of the profile's.
    #[arg(long, value_name = "PATH")]
    replica: Option<PathBuf>,
    /// Desktop profile (default: $IWILLDO_PROFILE, else "default").
    #[arg(long, value_name = "NAME")]
    profile: Option<String>,
    /// Config file (default: ~/.config/iwilldo/config.toml).
    #[arg(long, value_name = "PATH")]
    #[cfg_attr(
        windows,
        arg(help = "Config file (default: %APPDATA%\\iwilldo\\config.toml)")
    )]
    config: Option<PathBuf>,
    /// The quick-add window: a task's name, when and where. Enter adds it
    /// and closes, Esc closes. Bind it to a key in your compositor
    /// (docs/desktop.md).
    #[arg(long)]
    quick_add: bool,
    /// Render a fixed view model (a `fixtures/viewmodels` file) without a
    /// core, for screenshots and debugging. Repeat it to show several in
    /// turn (with --ready-file).
    #[arg(long, value_name = "FILE.json")]
    fixture: Vec<PathBuf>,
    /// With --fixture: render in this theme (default: the fixture's own).
    #[arg(long, value_enum)]
    theme: Option<ThemeArg>,
    /// With --fixture: a file listing `<name> <light|dark> <FILE.json>` per
    /// line, shown in turn (the screenshot tool's batch), each optionally
    /// followed by `text <typed>` or `drag <from> -> <to>`.
    #[arg(long, value_name = "PATH", hide = true)]
    shots: Option<PathBuf>,
    /// Write the painted layout here once the loaded panes are on screen
    /// (for screenshot and pointer-driving tools); with fixtures, the index
    /// of the fixture on screen, then wait for the file's removal.
    #[arg(long, value_name = "PATH", hide = true)]
    ready_file: Option<PathBuf>,
    /// Print the screenshot set's held drags, `<scene> <fixture> <spec>`
    /// per line, and exit (the screenshot tool's list).
    #[arg(long, hide = true)]
    drag_scenes: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ThemeArg {
    Light,
    Dark,
}

/// A shot's theme: `light` or `dark` (the default of each), or a theme by
/// its serde name (`tokyo_night`).
fn shot_theme(raw: &str) -> Option<PaletteName> {
    match raw {
        "dark" => Some(palette::default_name(true)),
        "light" => Some(palette::default_name(false)),
        other => serde_json::from_value(serde_json::Value::String(other.to_owned())).ok(),
    }
}

fn shots(cli: &Cli) -> Result<Vec<Shot>, String> {
    let theme = cli
        .theme
        .map(|t| palette::default_name(matches!(t, ThemeArg::Dark)));
    let mut shots = Vec::new();
    for path in &cli.fixture {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        shots.push(Shot::new(name, iwilldo_desktop::load_fixture(path, theme)?));
    }
    if let Some(list) = &cli.shots {
        let text = std::fs::read_to_string(list).map_err(|e| format!("{}: {e}", list.display()))?;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            // `<name> <theme> <file>[ text <typed…>| drag <spec>]`
            let mut parts = line.splitn(4, ' ');
            let (Some(name), Some(theme), Some(path)) = (parts.next(), parts.next(), parts.next())
            else {
                return Err(format!("{}: bad line {line:?}", list.display()));
            };
            let theme = shot_theme(theme)
                .ok_or_else(|| format!("{}: bad theme {theme:?}", list.display()))?;
            let vm = iwilldo_desktop::load_fixture(std::path::Path::new(path), Some(theme))?;
            let shot = Shot::new(name.to_owned(), vm)
                .with_extra(parts.next().unwrap_or(""))
                .map_err(|e| format!("{}: {e}", list.display()))?;
            shots.push(shot);
        }
    }
    Ok(shots)
}

/// The arguments for the main window on the same profile and config.
fn main_args(cli: &Cli) -> Vec<OsString> {
    let mut args = Vec::new();
    for (flag, value) in [
        ("--replica", cli.replica.as_ref().map(OsString::from)),
        ("--profile", cli.profile.as_ref().map(OsString::from)),
        ("--config", cli.config.as_ref().map(OsString::from)),
    ] {
        if let Some(value) = value {
            args.extend([flag.into(), value]);
        }
    }
    args
}

fn main() -> ExitCode {
    startup::init();
    let cli = Cli::try_parse().unwrap_or_else(|e| startup::exit_with(&e));
    if cli.drag_scenes {
        for (scene, fixture, spec) in iwilldo_desktop::DRAG_SCENES {
            println!("{scene} {fixture} {spec}");
        }
        return ExitCode::SUCCESS;
    }
    let profile = match Profile::resolve(cli.replica.as_deref(), cli.profile.as_deref()) {
        Ok(profile) => profile,
        Err(e) => {
            startup::report(&e.to_string());
            return ExitCode::from(2);
        }
    };
    let (config, notices) = iwilldo_config::load_or_default(cli.config.as_deref());
    let mode = if cli.fixture.is_empty() && cli.shots.is_none() {
        if cli.quick_add {
            Mode::QuickAdd {
                main_args: main_args(&cli),
            }
        } else {
            Mode::App
        }
    } else {
        match shots(&cli) {
            Ok(shots) => Mode::Fixtures {
                shots,
                quick_add: cli.quick_add,
            },
            Err(e) => {
                startup::report(&e);
                return ExitCode::from(2);
            }
        }
    };
    match iwilldo_desktop::run(Launch {
        profile,
        config,
        notices,
        ready_file: cli.ready_file,
        mode,
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            startup::report(&e);
            ExitCode::FAILURE
        }
    }
}
