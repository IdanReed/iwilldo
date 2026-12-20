//! Where a desktop profile's replica lives.
//!
//! `$XDG_DATA_HOME/iwilldo/<profile>/replica.db` (falling back to
//! `~/.local/share`), with the profile from `--profile`, else
//! `IWILLDO_PROFILE`, else `default`. `--replica <path>` overrides it all
//! (tests, scratch replicas).

use std::path::{Path, PathBuf};

/// The profile used when neither `--profile` nor `IWILLDO_PROFILE` names one.
pub const DEFAULT_PROFILE: &str = "default";
/// The environment variable naming the profile.
pub const PROFILE_ENV: &str = "IWILLDO_PROFILE";
/// The replica's file name inside a profile directory.
pub const REPLICA_FILE: &str = "replica.db";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PathError {
    #[error("invalid profile name {0:?}: use letters, digits, '.', '_' or '-'")]
    InvalidProfile(String),
    #[error("neither XDG_DATA_HOME nor HOME is set, so there is no data directory")]
    NoDataDir,
}

/// The replica path for these command-line options.
///
/// `replica` (from `--replica`) wins; otherwise the profile (from
/// `--profile`, else `IWILLDO_PROFILE`, else [`DEFAULT_PROFILE`]) picks a
/// directory under the XDG data dir.
///
/// # Errors
/// An invalid profile name, or no `XDG_DATA_HOME`/`HOME` to anchor it.
pub fn replica_path(replica: Option<&Path>, profile: Option<&str>) -> Result<PathBuf, PathError> {
    if let Some(path) = replica {
        return Ok(path.to_path_buf());
    }
    let env_profile = std::env::var(PROFILE_ENV).ok();
    let profile = profile
        .or(env_profile.as_deref().filter(|p| !p.is_empty()))
        .unwrap_or(DEFAULT_PROFILE);
    profile_replica(
        &data_dir(
            std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
            std::env::var_os("HOME").map(PathBuf::from),
        )?,
        profile,
    )
}

/// `<data_dir>/iwilldo/<profile>/replica.db`.
///
/// # Errors
/// If `profile` isn't a plain name (it must not escape the data dir).
pub fn profile_replica(data_dir: &Path, profile: &str) -> Result<PathBuf, PathError> {
    let valid = !profile.is_empty()
        && profile != "."
        && profile != ".."
        && profile
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid {
        return Err(PathError::InvalidProfile(profile.to_owned()));
    }
    Ok(data_dir.join("iwilldo").join(profile).join(REPLICA_FILE))
}

/// The XDG data dir: `$XDG_DATA_HOME` if it is absolute, else
/// `$HOME/.local/share` (the XDG base-directory spec).
///
/// # Errors
/// If neither is usable.
pub fn data_dir(
    xdg_data_home: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Result<PathBuf, PathError> {
    match (xdg_data_home, home) {
        (Some(xdg), _) if xdg.is_absolute() => Ok(xdg),
        (_, Some(home)) if home.is_absolute() => Ok(home.join(".local").join("share")),
        _ => Err(PathError::NoDataDir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_replica_wins() {
        let p = replica_path(Some(Path::new("/tmp/x.db")), Some("work")).unwrap();
        assert_eq!(p, PathBuf::from("/tmp/x.db"));
    }

    #[test]
    fn profile_directory_layout() {
        let p = profile_replica(Path::new("/data"), "work").unwrap();
        assert_eq!(p, PathBuf::from("/data/iwilldo/work/replica.db"));
    }

    #[test]
    fn profile_names_cannot_escape() {
        for bad in ["", ".", "..", "a/b", "../x", "with space"] {
            assert_eq!(
                profile_replica(Path::new("/data"), bad),
                Err(PathError::InvalidProfile(bad.to_owned())),
                "{bad:?}"
            );
        }
        assert!(profile_replica(Path::new("/data"), "my-profile_2.x").is_ok());
    }

    #[test]
    fn xdg_data_home_then_home() {
        assert_eq!(
            data_dir(Some("/xdg".into()), Some("/home/u".into())),
            Ok(PathBuf::from("/xdg"))
        );
        // A relative XDG_DATA_HOME is invalid per the spec and is ignored.
        assert_eq!(
            data_dir(Some("rel".into()), Some("/home/u".into())),
            Ok(PathBuf::from("/home/u/.local/share"))
        );
        assert_eq!(data_dir(None, None), Err(PathError::NoDataDir));
    }
}
