use std::{path::PathBuf, process::ExitCode};

use clap::Parser;
use iwilldo_desktop::Launch;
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
    config: Option<PathBuf>,
    /// Write the painted layout here once the loaded panes are on screen
    /// (for screenshot and pointer-driving tools).
    #[arg(long, value_name = "PATH", hide = true)]
    ready_file: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let profile = match Profile::resolve(cli.replica.as_deref(), cli.profile.as_deref()) {
        Ok(profile) => profile,
        Err(e) => {
            eprintln!("iwilldo-desktop: {e}");
            return ExitCode::from(2);
        }
    };
    let (config, notices) = iwilldo_config::load_or_default(cli.config.as_deref());
    match iwilldo_desktop::run(Launch {
        profile,
        config,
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
