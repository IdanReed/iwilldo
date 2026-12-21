use std::{path::PathBuf, process::ExitCode};

use clap::Parser;
use iwilldo_desktop::Launch;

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
    config: Option<PathBuf>,
    /// Write the painted layout here once the loaded lists are on screen
    /// (for screenshot and pointer-driving tools).
    #[arg(long, value_name = "PATH", hide = true)]
    ready_file: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let replica =
        match iwilldo_runtime::replica_path(cli.replica.as_deref(), cli.profile.as_deref()) {
            Ok(path) => path,
            Err(e) => {
                eprintln!("iwilldo-desktop: {e}");
                return ExitCode::from(2);
            }
        };
    let mut notices = Vec::new();
    let keymap = match cli.config.or_else(iwilldo_config::default_path) {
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
    match iwilldo_desktop::run(Launch {
        replica,
        keymap,
        notices,
        ready_file: cli.ready_file,
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("iwilldo-desktop: {e}");
            ExitCode::FAILURE
        }
    }
}
