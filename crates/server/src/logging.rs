//! Log output (see `docs/server.md`): `tracing` events on stderr, filtered by
//! `RUST_LOG` (default `info`), as text or JSON lines.
//!
//! - `IWILLDO_LOG_FORMAT`: `text` (default) or `json` (one object per line,
//!   fields flattened, never coloured).
//! - `IWILLDO_LOG_COLOR`: `auto` (default: colour only when stderr is a
//!   terminal and `NO_COLOR` is unset or empty), `always` or `never`.
//!
//! Containers, CI logs and files redirected with `2>` therefore get plain text.

use crate::config::ConfigError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogFormat {
    Text,
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogConfig {
    pub format: LogFormat,
    /// ANSI colour codes in text output.
    pub ansi: bool,
}

impl LogConfig {
    /// From the environment, for a process whose stderr is a terminal or not.
    pub fn from_env(stderr_is_terminal: bool) -> Result<LogConfig, ConfigError> {
        Self::from_lookup(|k| std::env::var(k).ok(), stderr_is_terminal)
    }

    /// Reads the settings through `get` (testable without touching the
    /// process environment). Empty values count as unset.
    pub fn from_lookup(
        get: impl Fn(&str) -> Option<String>,
        stderr_is_terminal: bool,
    ) -> Result<LogConfig, ConfigError> {
        let var = |k: &str| {
            get(k)
                .map(|v| v.trim().to_ascii_lowercase())
                .filter(|v| !v.is_empty())
        };
        let format = match var("IWILLDO_LOG_FORMAT").as_deref() {
            None | Some("text") => LogFormat::Text,
            Some("json") => LogFormat::Json,
            Some(other) => {
                return Err(ConfigError {
                    var: "IWILLDO_LOG_FORMAT",
                    message: format!("{other:?} is not text or json"),
                });
            }
        };
        let colour = match var("IWILLDO_LOG_COLOR").as_deref() {
            None | Some("auto") => stderr_is_terminal && var("NO_COLOR").is_none(),
            Some("always") => true,
            Some("never") => false,
            Some(other) => {
                return Err(ConfigError {
                    var: "IWILLDO_LOG_COLOR",
                    message: format!("{other:?} is not auto, always or never"),
                });
            }
        };
        Ok(LogConfig {
            format,
            ansi: colour && format == LogFormat::Text,
        })
    }

    /// Installs the global subscriber (once per process).
    pub fn init(self) {
        let filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
        let builder = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr);
        match self.format {
            LogFormat::Text => builder.with_ansi(self.ansi).init(),
            LogFormat::Json => builder.json().flatten_event(true).with_ansi(false).init(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(vars: &[(&str, &str)], tty: bool) -> Result<LogConfig, ConfigError> {
        LogConfig::from_lookup(
            |k| {
                vars.iter()
                    .find(|(name, _)| *name == k)
                    .map(|(_, v)| (*v).to_owned())
            },
            tty,
        )
    }

    fn text(ansi: bool) -> LogConfig {
        LogConfig {
            format: LogFormat::Text,
            ansi,
        }
    }

    #[test]
    fn colour_only_on_a_terminal_by_default() {
        assert_eq!(config(&[], true).unwrap(), text(true));
        assert_eq!(config(&[], false).unwrap(), text(false));
        assert_eq!(
            config(&[("IWILLDO_LOG_COLOR", "auto")], false).unwrap(),
            text(false)
        );
        assert_eq!(
            config(&[("IWILLDO_LOG_COLOR", "")], true).unwrap(),
            text(true)
        );
    }

    #[test]
    fn no_color_and_the_override() {
        assert_eq!(config(&[("NO_COLOR", "1")], true).unwrap(), text(false));
        assert_eq!(config(&[("NO_COLOR", "")], true).unwrap(), text(true));
        assert_eq!(
            config(&[("IWILLDO_LOG_COLOR", "always")], false).unwrap(),
            text(true)
        );
        assert_eq!(
            config(&[("IWILLDO_LOG_COLOR", "Always"), ("NO_COLOR", "1")], false).unwrap(),
            text(true),
            "an explicit choice wins over NO_COLOR"
        );
        assert_eq!(
            config(&[("IWILLDO_LOG_COLOR", "never")], true).unwrap(),
            text(false)
        );
    }

    #[test]
    fn json_is_never_coloured() {
        let json = LogConfig {
            format: LogFormat::Json,
            ansi: false,
        };
        assert_eq!(
            config(&[("IWILLDO_LOG_FORMAT", "json")], true).unwrap(),
            json
        );
        assert_eq!(
            config(
                &[
                    ("IWILLDO_LOG_FORMAT", " JSON "),
                    ("IWILLDO_LOG_COLOR", "always")
                ],
                true
            )
            .unwrap(),
            json
        );
        assert_eq!(
            config(&[("IWILLDO_LOG_FORMAT", "text")], false).unwrap(),
            text(false)
        );
    }

    #[test]
    fn bad_values_name_the_variable() {
        let e = config(&[("IWILLDO_LOG_FORMAT", "xml")], false).unwrap_err();
        assert_eq!(e.var, "IWILLDO_LOG_FORMAT");
        let e = config(&[("IWILLDO_LOG_COLOR", "yes")], false).unwrap_err();
        assert_eq!(e.var, "IWILLDO_LOG_COLOR");
    }
}
