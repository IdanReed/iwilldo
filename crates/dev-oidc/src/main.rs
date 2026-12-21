//! `dev-oidc`: a local stand-in for Authentik (see the library docs and
//! `docs/server.md` §dev-oidc).
//!
//! ```text
//! dev-oidc serve --port 10313                         # alice signed in, app redirect allowed
//! dev-oidc serve --port 10313 --user alice --user bob:bob@home.lan --picker
//! dev-oidc serve --port 10313 --issuer http://10.0.2.2:10313/application/o/iwilldo/
//! dev-oidc mint  --key /tmp/dev-oidc.json --sub alice
//! dev-oidc keygen --out /tmp/dev-oidc.json --alg ES256
//! ```

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use iwilldo_dev_oidc::{
    Alg, DEFAULT_AUDIENCE, DEFAULT_LOOPBACK_PATH, DEFAULT_REDIRECT_URI, DEFAULT_SLUG, Issuer,
    Settings, SigningKey, TokenSpec, User,
};

const DEFAULT_LISTEN: &str = "127.0.0.1:10313";

#[derive(Parser)]
#[command(
    name = "dev-oidc",
    version,
    about = "Test OIDC issuer mirroring Authentik"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

fn parse_user(spec: &str) -> Result<User, String> {
    User::parse(spec).map_err(|e| e.to_string())
}

#[derive(Subcommand)]
enum Command {
    /// Serve discovery, JWKS and the login endpoints at
    /// http://<listen>/application/o/<slug>/ (Authentik's layout).
    Serve {
        #[arg(long, default_value = DEFAULT_LISTEN)]
        listen: SocketAddr,
        /// Shorthand for --listen 127.0.0.1:PORT (an Android emulator
        /// reaches it as 10.0.2.2:PORT).
        #[arg(long, conflicts_with = "listen")]
        port: Option<u16>,
        /// Key file; generated (with --alg) if missing. Without --key the
        /// key lives in memory only (`mint` cannot reuse it).
        #[arg(long)]
        key: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = Alg::RS256)]
        alg: Alg,
        #[arg(long, default_value = DEFAULT_SLUG)]
        slug: String,
        /// Issuer URL to advertise (`iss` and every discovery URL), if not
        /// http://<listen>/application/o/<slug>/. Must equal the server's
        /// IWILLDO_OIDC_ISSUER and be what the app can reach.
        #[arg(long)]
        issuer: Option<String>,
        /// The public client's id: `aud` and `azp`.
        #[arg(long, default_value = DEFAULT_AUDIENCE)]
        client_id: String,
        /// Allowed redirect (and post-logout redirect) URI, exact match.
        /// Repeatable; replaces the default.
        #[arg(long = "redirect-uri", default_value = DEFAULT_REDIRECT_URI)]
        redirect_uris: Vec<String>,
        /// Refuse the desktop's loopback redirect
        /// (http://127.0.0.1:<any port>/callback), allowed by default.
        #[arg(long)]
        no_loopback: bool,
        /// USERNAME[:EMAIL[:SUB]] (email defaults to USERNAME@example.com,
        /// sub to USERNAME). Repeatable. The first is signed in, so
        /// authorization requests redirect straight back with a code.
        #[arg(long = "user", default_value = "alice", value_parser = parse_user)]
        users: Vec<User>,
        /// Nobody is signed in: requests without a login_hint get a user picker.
        #[arg(long)]
        picker: bool,
        /// Access and ID token lifetime, seconds (Authentik's form: minutes=5).
        #[arg(long, default_value_t = 300)]
        access_token_ttl: u32,
        /// Refresh token lifetime, seconds (days=30).
        #[arg(long, default_value_t = 30 * 24 * 3600)]
        refresh_token_ttl: u32,
        /// Rotate the refresh token on refresh only when it expires within
        /// this many seconds; 0 rotates every time. Authentik's admin form
        /// pre-fills hours=1 (3600), which in practice never rotates.
        #[arg(long, default_value_t = 0)]
        refresh_token_threshold: u32,
        /// Authorization code lifetime, seconds (minutes=1).
        #[arg(long, default_value_t = 60)]
        code_ttl: u32,
        /// Do not log requests to stderr.
        #[arg(long)]
        quiet: bool,
    },
    /// Print a signed access token.
    Mint {
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        sub: String,
        /// preferred_username (defaults to the sub).
        #[arg(long)]
        username: Option<String>,
        #[arg(long)]
        email: Option<String>,
        /// Client id: `aud` and `azp`.
        #[arg(long, default_value = DEFAULT_AUDIENCE)]
        audience: String,
        /// `iss`; defaults to the issuer of `serve` with default flags.
        #[arg(long)]
        issuer: Option<String>,
        /// Lifetime in seconds.
        #[arg(long, default_value_t = 3600)]
        ttl: i64,
    },
    /// Write a new key file.
    Keygen {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, value_enum, default_value_t = Alg::RS256)]
        alg: Alg,
    },
}

fn default_issuer() -> String {
    iwilldo_dev_oidc::issuer_url(DEFAULT_LISTEN.parse().expect("valid"), DEFAULT_SLUG)
}

fn alg_name(alg: Alg) -> &'static str {
    match alg {
        Alg::RS256 => "RS256",
        Alg::ES256 => "ES256",
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::Serve {
            listen,
            port,
            key,
            alg,
            slug,
            issuer,
            client_id,
            redirect_uris,
            no_loopback,
            users,
            picker,
            access_token_ttl,
            refresh_token_ttl,
            refresh_token_threshold,
            code_ttl,
            quiet,
        } => {
            let key = match key {
                Some(path) => SigningKey::load_or_generate(&path, alg)?,
                None => SigningKey::generate(alg)?,
            };
            let listen = port.map_or(listen, |p| SocketAddr::from((Ipv4Addr::LOCALHOST, p)));
            let listener = tokio::net::TcpListener::bind(listen).await?;
            let mut addr = listener.local_addr()?;
            if addr.ip().is_unspecified() {
                addr.set_ip(Ipv4Addr::LOCALHOST.into());
            }
            let url = issuer.unwrap_or_else(|| iwilldo_dev_oidc::issuer_url(addr, &slug));
            let issuer = Issuer::new(url, client_id, key);
            let logged_in = (!picker).then(|| users[0].clone());
            issuer.configure(|s| {
                *s = Settings {
                    redirect_uris,
                    loopback_path: (!no_loopback).then(|| DEFAULT_LOOPBACK_PATH.to_owned()),
                    users,
                    logged_in,
                    access_token_ttl_secs: access_token_ttl.into(),
                    refresh_token_ttl_secs: refresh_token_ttl.into(),
                    refresh_token_threshold_secs: refresh_token_threshold.into(),
                    code_ttl_secs: code_ttl.into(),
                    verbose: !quiet,
                }
            });
            print_banner(&issuer, listener.local_addr()?);
            let _running = iwilldo_dev_oidc::serve(listener, issuer)?;
            tokio::signal::ctrl_c().await?;
        }
        Command::Mint {
            key,
            sub,
            username,
            email,
            audience,
            issuer,
            ttl,
        } => {
            let key = SigningKey::load(&key)?;
            let issuer = Issuer::new(issuer.unwrap_or_else(default_issuer), audience, key);
            let mut spec = TokenSpec::new(sub).ttl_secs(ttl);
            spec.username = username;
            spec.email = email;
            println!("{}", issuer.mint(&spec));
        }
        Command::Keygen { out, alg } => {
            let key = SigningKey::generate(alg)?;
            key.save(&out)?;
            println!(
                "dev-oidc: wrote {} key {} to {}",
                alg_name(alg),
                key.kid(),
                out.display()
            );
        }
    }
    Ok(())
}

fn print_banner(issuer: &Issuer, bound: SocketAddr) {
    let s = issuer.settings();
    let key = issuer.current_key();
    let users: Vec<String> = s
        .users
        .iter()
        .map(|u| {
            let signed_in = s.logged_in.as_ref() == Some(u);
            format!(
                "{} <{}> sub={}{}",
                u.username,
                u.email,
                u.sub,
                if signed_in { " (signed in)" } else { "" }
            )
        })
        .collect();
    let rotation = match s.refresh_token_threshold_secs {
        0 => "rotated on every refresh".to_owned(),
        t => format!("rotated when within {t} s of expiry"),
    };
    println!("dev-oidc: listening on {bound}");
    println!("dev-oidc: issuer     {}", issuer.url());
    println!("dev-oidc: discovery  {}", issuer.discovery_url());
    println!("dev-oidc: jwks       {}", issuer.jwks_url());
    println!("dev-oidc: authorize  {}", issuer.authorization_endpoint());
    println!("dev-oidc: token      {}", issuer.token_endpoint());
    println!(
        "dev-oidc: client_id  {} (public, PKCE S256)",
        issuer.audience()
    );
    println!("dev-oidc: redirects  {}", s.redirect_uris.join(", "));
    if let Some(path) = &s.loopback_path {
        println!("dev-oidc: loopback   http://127.0.0.1:<port>{path}");
    }
    println!("dev-oidc: users      {}", users.join("; "));
    if s.logged_in.is_none() {
        println!("dev-oidc: sign-in    user picker (or login_hint=<username>)");
    }
    println!(
        "dev-oidc: lifetimes  access {} s, refresh {} s ({rotation}), code {} s",
        s.access_token_ttl_secs, s.refresh_token_ttl_secs, s.code_ttl_secs
    );
    println!(
        "dev-oidc: key        {} kid {}",
        alg_name(key.alg()),
        key.kid()
    );
}
