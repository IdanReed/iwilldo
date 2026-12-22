//! `iwilldo-server` (ADR 0003 §Server): `serve` (default), `healthcheck`,
//! `import-wbd`, `reset-dataset`, `rotate-server-id`, `agent create|list|revoke`.
//! Configuration comes from `IWILLDO_*` (`docs/server.md`); flags override it.

use std::io::IsTerminal;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use iwilldo_domain::Id;
use iwilldo_server::cli::{self, CliError};
use iwilldo_server::config::{self, Config, DEFAULT_LISTEN};
use iwilldo_server::logging::LogConfig;

#[derive(Parser)]
#[command(
    name = "iwilldo-server",
    version,
    about = "IWillDo's sync server (sync, events, management API, MCP, REST) and its admin commands",
    after_help = "Configuration: IWILLDO_DATA_DIR, IWILLDO_LISTEN, IWILLDO_OIDC_ISSUER, \
IWILLDO_OIDC_AUDIENCE, IWILLDO_TZ, ... (docs/server.md). Logs go to stderr \
(RUST_LOG, IWILLDO_LOG_FORMAT=text|json, IWILLDO_LOG_COLOR=auto|always|never)."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Args, Clone, Default)]
struct DataDir {
    /// The data directory holding iwilldo.db [env: IWILLDO_DATA_DIR, default /data].
    #[arg(long)]
    data_dir: Option<PathBuf>,
}

impl DataDir {
    fn get(self) -> PathBuf {
        self.data_dir.unwrap_or_else(config::data_dir_from_env)
    }
}

#[derive(Subcommand)]
enum Command {
    /// Serve (the default).
    Serve {
        /// Bind address [env: IWILLDO_LISTEN, default 0.0.0.0:8080].
        #[arg(long)]
        listen: Option<SocketAddr>,
        #[command(flatten)]
        data_dir: DataDir,
        /// The users' IANA time zone [env: IWILLDO_TZ, default UTC].
        #[arg(long)]
        tz: Option<String>,
    },
    /// Exit 0 iff GET /api/health answers 200 (ADDR defaults to IWILLDO_LISTEN).
    Healthcheck { addr: Option<String> },
    /// Replace everything with the fork's data (a new dataset id) and write
    /// the legacy archive.
    ImportWbd {
        /// The fork's storage directory (or its db/).
        db_dir: PathBuf,
        /// Where the legacy archive goes (absent or empty).
        #[arg(long)]
        archive: PathBuf,
        /// The users' IANA time zone [env: IWILLDO_TZ, default UTC].
        #[arg(long)]
        tz: Option<String>,
        #[command(flatten)]
        data_dir: DataDir,
    },
    /// Empty every space under a new dataset id (users, spaces, members and
    /// agents stay); devices discard their replicas.
    ResetDataset {
        #[command(flatten)]
        data_dir: DataDir,
    },
    /// Give the database a new server id after restoring it from a copy, so
    /// devices re-send their whole state.
    RotateServerId {
        #[command(flatten)]
        data_dir: DataDir,
    },
    /// Agent tokens for MCP and the REST subset.
    Agent {
        #[command(subcommand)]
        command: AgentCommand,
    },
}

#[derive(Subcommand)]
enum AgentCommand {
    /// Create an agent for a user and print its token (once).
    Create {
        /// The user's Authentik username (or their id, from `GET /api/v1/me`).
        #[arg(long)]
        user: String,
        name: String,
        #[command(flatten)]
        data_dir: DataDir,
    },
    /// List a user's agents.
    List {
        /// The user's Authentik username (or their id).
        #[arg(long)]
        user: String,
        #[command(flatten)]
        data_dir: DataDir,
    },
    /// Revoke an agent and its tokens.
    Revoke {
        agent: Id,
        #[command(flatten)]
        data_dir: DataDir,
    },
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn tz(flag: Option<String>) -> Result<chrono_tz::Tz, CliError> {
    match flag {
        Some(name) => config::parse_tz(&name).map_err(CliError::Usage),
        None => config::tz_from_lookup(|k| std::env::var(k).ok())
            .map_err(|e| CliError::Usage(e.to_string())),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command.unwrap_or(Command::Serve {
        listen: None,
        data_dir: DataDir::default(),
        tz: None,
    }) {
        Command::Serve {
            listen,
            data_dir,
            tz,
        } => return serve(listen, data_dir.data_dir, tz),
        Command::Healthcheck { addr } => return healthcheck(addr),
        Command::ImportWbd {
            db_dir,
            archive,
            tz: zone,
            data_dir,
        } => tz(zone)
            .and_then(|tz| cli::import_wbd(&data_dir.get(), &db_dir, &archive, tz, now_ms())),
        Command::ResetDataset { data_dir } => cli::reset_dataset(&data_dir.get(), now_ms()),
        Command::RotateServerId { data_dir } => cli::rotate_server_id(&data_dir.get()),
        Command::Agent { command } => match command {
            AgentCommand::Create {
                user,
                name,
                data_dir,
            } => cli::agent_create(&data_dir.get(), &user, &name, now_ms()),
            AgentCommand::List { user, data_dir } => cli::agent_list(&data_dir.get(), &user),
            AgentCommand::Revoke { agent, data_dir } => cli::agent_revoke(&data_dir.get(), agent),
        },
    };
    match result {
        Ok(out) => {
            print!("{}", cli::terminal_safe(&out));
            ExitCode::SUCCESS
        }
        Err(CliError::Usage(e)) => {
            eprintln!("iwilldo-server: {}", cli::terminal_safe(&e));
            ExitCode::from(2)
        }
        Err(CliError::Failed(e)) => {
            eprintln!("iwilldo-server: {}", cli::terminal_safe(&e));
            ExitCode::FAILURE
        }
    }
}

fn serve(listen: Option<SocketAddr>, data_dir: Option<PathBuf>, tz: Option<String>) -> ExitCode {
    match LogConfig::from_env(std::io::stderr().is_terminal()) {
        Ok(log) => log.init(),
        Err(e) => {
            eprintln!("iwilldo-server: configuration error: {e}");
            return ExitCode::from(2);
        }
    }
    let mut config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("iwilldo-server: configuration error: {e}");
            return ExitCode::from(2);
        }
    };
    if let Some(listen) = listen {
        config.listen = listen;
    }
    if let Some(dir) = data_dir {
        config.data_dir = dir;
    }
    if let Some(name) = tz {
        match config::parse_tz(&name) {
            Ok(tz) => config.tz = tz,
            Err(e) => {
                eprintln!("iwilldo-server: --tz: {e}");
                return ExitCode::from(2);
            }
        }
    }
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("iwilldo-server: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(iwilldo_server::run(config)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "iwilldo-server failed");
            ExitCode::FAILURE
        }
    }
}

fn healthcheck(addr: Option<String>) -> ExitCode {
    let listen = addr
        .or_else(|| std::env::var("IWILLDO_LISTEN").ok())
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_LISTEN.to_owned());
    let listen: SocketAddr = match listen.trim().parse() {
        Ok(a) => a,
        Err(_) => {
            eprintln!("iwilldo-server healthcheck: not a socket address: {listen:?}");
            return ExitCode::from(2);
        }
    };
    match iwilldo_server::healthcheck(listen) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("iwilldo-server healthcheck: {e}");
            ExitCode::FAILURE
        }
    }
}
