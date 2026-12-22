//! Configuration from the environment, overridable by `serve`'s flags
//! (`docs/server.md` §Configuration).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono_tz::Tz;

pub const DEFAULT_DATA_DIR: &str = "/data";
/// The database file inside the data directory.
pub const DB_FILE: &str = "iwilldo.db";
pub const DEFAULT_LISTEN: &str = "0.0.0.0:8080";
/// Largest accepted request body (a device's sync batch is the largest).
pub const DEFAULT_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Largest body `/api/mcp` and the REST subset accept: about a hundred
/// times the largest legal tool call (10,000 elements). Their bodies are
/// checked before the caller is authenticated, as the fork's are, so they
/// get a much smaller limit than sync, which authenticates first (review S1
/// #1).
pub const MAX_MCP_REST_BODY_BYTES: usize = 1024 * 1024;
/// How often the trash purge job runs (ADR 0003 §Server).
pub const DEFAULT_PURGE_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// Recurring generation (and the purge) before an MCP/REST access runs at
/// most this often per space (the fork's `WBD_TASK_GENERATION_INTERVAL_MS`).
pub const GENERATION_INTERVAL_MS: i64 = 60_000;

/// OIDC bearer-token validation (Authentik's per-application issuer).
#[derive(Clone, Debug)]
pub struct OidcConfig {
    /// Exact `iss`, e.g. `https://auth.idanreed.com/application/o/iwilldo/`.
    pub issuer: String,
    /// Accepted client ids: `aud` must contain one and `azp` must be one.
    pub audiences: Vec<String>,
    /// The JWKS URL; discovered from `<issuer>/.well-known/openid-configuration` when unset.
    pub jwks_url: Option<String>,
    /// Clock skew tolerated on `exp`/`nbf`.
    pub leeway: Duration,
    /// Minimum time between JWKS refetches triggered by an unknown `kid`.
    pub refresh_cooldown: Duration,
    /// Cached keys are refetched (lazily) after this long.
    pub jwks_ttl: Duration,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Holds [`DB_FILE`].
    pub data_dir: PathBuf,
    pub listen: SocketAddr,
    pub oidc: OidcConfig,
    /// The users' zone: "today" for server-side writes (generation, MCP,
    /// REST) and the importer's dates.
    pub tz: Tz,
    pub max_body_bytes: usize,
    pub purge_interval: Duration,
    /// Keep-alive comments on `/api/v1/events`, so proxies keep it open.
    pub sse_keepalive: Duration,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{var}: {message}")]
pub struct ConfigError {
    pub var: &'static str,
    pub message: String,
}

fn bad(var: &'static str, message: impl Into<String>) -> ConfigError {
    ConfigError {
        var,
        message: message.into(),
    }
}

/// `get(k)`, trimmed, with empty values counting as unset.
fn lookup(get: &impl Fn(&str) -> Option<String>, k: &str) -> Option<String> {
    get(k)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// The data directory from `IWILLDO_DATA_DIR` (for the admin commands,
/// which need nothing else).
pub fn data_dir_from_lookup(get: impl Fn(&str) -> Option<String>) -> PathBuf {
    lookup(&get, "IWILLDO_DATA_DIR")
        .unwrap_or_else(|| DEFAULT_DATA_DIR.to_owned())
        .into()
}

pub fn data_dir_from_env() -> PathBuf {
    data_dir_from_lookup(|k| std::env::var(k).ok())
}

/// The database inside a data directory.
pub fn db_path(data_dir: &Path) -> PathBuf {
    data_dir.join(DB_FILE)
}

/// An IANA zone name (`UTC`, `Asia/Jerusalem`).
pub fn parse_tz(name: &str) -> Result<Tz, String> {
    name.trim()
        .parse::<Tz>()
        .map_err(|_| format!("unknown time zone {name:?}"))
}

/// `IWILLDO_TZ`, default UTC (ADR 0002 §Dates).
pub fn tz_from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Tz, ConfigError> {
    match lookup(&get, "IWILLDO_TZ") {
        None => Ok(Tz::UTC),
        Some(name) => parse_tz(&name).map_err(|e| bad("IWILLDO_TZ", e)),
    }
}

impl Config {
    pub fn from_env() -> Result<Config, ConfigError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Reads every setting through `get` (testable without touching the
    /// process environment). Empty values count as unset.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, ConfigError> {
        let var = |k: &str| lookup(&get, k);
        let required = |k: &'static str| var(k).ok_or_else(|| bad(k, "required"));
        let secs = |k: &'static str, default: u64| -> Result<Duration, ConfigError> {
            match var(k) {
                None => Ok(Duration::from_secs(default)),
                Some(v) => v
                    .parse()
                    .map(Duration::from_secs)
                    .map_err(|_| bad(k, format!("not a number of seconds: {v:?}"))),
            }
        };

        let listen = var("IWILLDO_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.to_owned());
        let listen = listen.parse().map_err(|_| {
            bad(
                "IWILLDO_LISTEN",
                format!("not a socket address: {listen:?}"),
            )
        })?;

        let audiences: Vec<String> = required("IWILLDO_OIDC_AUDIENCE")?
            .split(',')
            .map(|a| a.trim().to_owned())
            .filter(|a| !a.is_empty())
            .collect();
        if audiences.is_empty() {
            return Err(bad("IWILLDO_OIDC_AUDIENCE", "no client id"));
        }

        let max_body_bytes =
            match var("IWILLDO_MAX_BODY_BYTES") {
                None => DEFAULT_MAX_BODY_BYTES,
                Some(v) => v.parse().ok().filter(|n| *n > 0).ok_or_else(|| {
                    bad("IWILLDO_MAX_BODY_BYTES", format!("not a byte count: {v:?}"))
                })?,
            };
        let purge_interval = secs(
            "IWILLDO_PURGE_INTERVAL_SECS",
            DEFAULT_PURGE_INTERVAL.as_secs(),
        )?;
        if purge_interval.is_zero() {
            return Err(bad("IWILLDO_PURGE_INTERVAL_SECS", "must be positive"));
        }
        let sse_keepalive = secs("IWILLDO_SSE_KEEPALIVE_SECS", 15)?;
        if sse_keepalive.is_zero() {
            return Err(bad("IWILLDO_SSE_KEEPALIVE_SECS", "must be positive"));
        }

        Ok(Config {
            data_dir: data_dir_from_lookup(&get),
            listen,
            oidc: OidcConfig {
                issuer: required("IWILLDO_OIDC_ISSUER")?,
                audiences,
                jwks_url: var("IWILLDO_OIDC_JWKS_URL"),
                leeway: secs("IWILLDO_JWT_LEEWAY_SECS", 60)?,
                refresh_cooldown: secs("IWILLDO_JWKS_REFRESH_COOLDOWN_SECS", 30)?,
                jwks_ttl: secs("IWILLDO_JWKS_TTL_SECS", 3600)?,
            },
            tz: tz_from_lookup(&get)?,
            max_body_bytes,
            purge_interval,
            sse_keepalive,
        })
    }

    pub fn db_path(&self) -> PathBuf {
        db_path(&self.data_dir)
    }

    /// The body limit of `/api/mcp` and the REST subset.
    pub fn mcp_rest_body_limit(&self) -> usize {
        self.max_body_bytes.min(MAX_MCP_REST_BODY_BYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |k| map.get(k).cloned()
    }

    const MIN: &[(&str, &str)] = &[
        (
            "IWILLDO_OIDC_ISSUER",
            "https://auth.example/application/o/iwilldo/",
        ),
        ("IWILLDO_OIDC_AUDIENCE", "iwilldo"),
    ];

    #[test]
    fn defaults() {
        let c = Config::from_lookup(lookup(MIN)).unwrap();
        assert_eq!(c.data_dir, PathBuf::from(DEFAULT_DATA_DIR));
        assert_eq!(c.db_path(), PathBuf::from("/data/iwilldo.db"));
        assert_eq!(c.listen, DEFAULT_LISTEN.parse().unwrap());
        assert_eq!(c.oidc.audiences, ["iwilldo"]);
        assert_eq!(c.oidc.jwks_url, None);
        assert_eq!(c.oidc.leeway, Duration::from_secs(60));
        assert_eq!(c.oidc.refresh_cooldown, Duration::from_secs(30));
        assert_eq!(c.oidc.jwks_ttl, Duration::from_secs(3600));
        assert_eq!(c.tz, Tz::UTC);
        assert_eq!(c.max_body_bytes, DEFAULT_MAX_BODY_BYTES);
        assert_eq!(c.purge_interval, DEFAULT_PURGE_INTERVAL);
        assert_eq!(c.sse_keepalive, Duration::from_secs(15));
    }

    #[test]
    fn everything_set() {
        let mut pairs = MIN.to_vec();
        pairs.extend([
            ("IWILLDO_DATA_DIR", "/tmp/iwd"),
            ("IWILLDO_LISTEN", "127.0.0.1:10312"),
            ("IWILLDO_OIDC_AUDIENCE", " iwilldo , iwilldo-dev ,"),
            (
                "IWILLDO_OIDC_JWKS_URL",
                "https://auth.example/application/o/iwilldo/jwks/",
            ),
            ("IWILLDO_TZ", "Asia/Jerusalem"),
            ("IWILLDO_MAX_BODY_BYTES", "1024"),
            ("IWILLDO_JWT_LEEWAY_SECS", "5"),
            ("IWILLDO_JWKS_REFRESH_COOLDOWN_SECS", "0"),
            ("IWILLDO_JWKS_TTL_SECS", "60"),
            ("IWILLDO_PURGE_INTERVAL_SECS", "10"),
            ("IWILLDO_SSE_KEEPALIVE_SECS", "2"),
        ]);
        let c = Config::from_lookup(lookup(&pairs)).unwrap();
        assert_eq!(c.db_path(), PathBuf::from("/tmp/iwd/iwilldo.db"));
        assert_eq!(c.listen.port(), 10312);
        assert_eq!(c.oidc.audiences, ["iwilldo", "iwilldo-dev"]);
        assert_eq!(c.tz, Tz::Asia__Jerusalem);
        assert_eq!(c.max_body_bytes, 1024);
        assert_eq!(c.oidc.leeway, Duration::from_secs(5));
        assert_eq!(c.oidc.refresh_cooldown, Duration::ZERO);
        assert_eq!(c.oidc.jwks_ttl, Duration::from_secs(60));
        assert_eq!(c.purge_interval, Duration::from_secs(10));
        assert_eq!(c.sse_keepalive, Duration::from_secs(2));
    }

    #[test]
    fn the_zone_is_iwilldo_tz_only() {
        // TZ (the container's zone) is not the users' zone.
        let mut pairs = MIN.to_vec();
        pairs.push(("TZ", "America/New_York"));
        assert_eq!(Config::from_lookup(lookup(&pairs)).unwrap().tz, Tz::UTC);
    }

    #[test]
    fn errors_name_the_variable() {
        let err = |pairs: &[(&str, &str)]| Config::from_lookup(lookup(pairs)).unwrap_err().var;
        assert_eq!(err(&MIN[1..]), "IWILLDO_OIDC_ISSUER");
        assert_eq!(err(&MIN[..1]), "IWILLDO_OIDC_AUDIENCE");
        for (var, value) in [
            ("IWILLDO_LISTEN", "nope"),
            ("IWILLDO_OIDC_AUDIENCE", " , "),
            ("IWILLDO_TZ", "Mars/Olympus_Mons"),
            ("IWILLDO_MAX_BODY_BYTES", "0"),
            ("IWILLDO_JWT_LEEWAY_SECS", "-1"),
            ("IWILLDO_PURGE_INTERVAL_SECS", "0"),
            ("IWILLDO_SSE_KEEPALIVE_SECS", "x"),
        ] {
            let mut pairs = MIN.to_vec();
            pairs.push((var, value));
            assert_eq!(err(&pairs), var, "{var}={value}");
        }
    }

    #[test]
    fn admin_commands_need_only_the_data_dir() {
        assert_eq!(
            data_dir_from_lookup(lookup(&[])),
            PathBuf::from(DEFAULT_DATA_DIR)
        );
        assert_eq!(
            data_dir_from_lookup(lookup(&[("IWILLDO_DATA_DIR", " /srv/x ")])),
            PathBuf::from("/srv/x")
        );
        assert_eq!(tz_from_lookup(lookup(&[])).unwrap(), Tz::UTC);
        assert!(parse_tz("Europe/Berlin").is_ok());
        assert!(parse_tz("Nowhere").is_err());
    }
}
