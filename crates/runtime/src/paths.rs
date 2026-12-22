//! Where a desktop profile keeps its files (PLAN §1 "Desktop replica", §4).
//!
//! - The replica: `$XDG_DATA_HOME/iwilldo/<profile>/replica.db` (falling
//!   back to `~/.local/share`), shared by every process of the profile.
//!   Exports of unsynced changes (on a dataset change) go next to it.
//! - The session: `$XDG_STATE_HOME/iwilldo/<profile>/session.json` (falling
//!   back to `~/.local/state`), mode 0600, unless the Secret Service holds it.
//!
//! On Windows both are in `%LOCALAPPDATA%\iwilldo\<profile>\` (falling back
//! to `%USERPROFILE%\AppData\Local`), and the session file is encrypted;
//! `XDG_DATA_HOME` and `XDG_STATE_HOME` still win when set to absolute paths.
//!
//! The profile is `--profile`, else `IWILLDO_PROFILE`, else `default`.
//! `--replica <path>` overrides it all (tests, scratch replicas): the session
//! then sits next to that file as `<file>.session.json`.

use std::path::{Path, PathBuf};

/// The profile used when neither `--profile` nor `IWILLDO_PROFILE` names one.
pub const DEFAULT_PROFILE: &str = "default";
/// The environment variable naming the profile.
pub const PROFILE_ENV: &str = "IWILLDO_PROFILE";
/// The replica's file name inside a profile directory.
pub const REPLICA_FILE: &str = "replica.db";
/// The session's file name inside a profile's state directory.
pub const SESSION_FILE: &str = "session.json";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PathError {
    #[error("invalid profile name {0:?}: use letters, digits, '.', '_' or '-'")]
    InvalidProfile(String),
    #[cfg_attr(
        not(windows),
        error("neither XDG_DATA_HOME nor HOME is set, so there is no data directory")
    )]
    #[cfg_attr(
        windows,
        error("neither LOCALAPPDATA nor USERPROFILE is set, so there is no data directory")
    )]
    NoDataDir,
}

/// Everything a process of one profile reads and writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// The profile's name, or the replica's path when given explicitly (the
    /// Secret Service entry is keyed by it).
    pub name: String,
    pub replica: PathBuf,
    /// The session file (0600) when no Secret Service holds the session.
    pub session_file: PathBuf,
    /// Where the core may have files written (`PlatformInfo::files_dir`).
    pub files_dir: PathBuf,
}

impl Profile {
    /// The profile for these command-line options.
    ///
    /// `replica` (from `--replica`) wins; otherwise the profile (from
    /// `--profile`, else `IWILLDO_PROFILE`, else [`DEFAULT_PROFILE`]) picks
    /// directories under the XDG data and state dirs.
    ///
    /// # Errors
    /// An invalid profile name, or no `XDG_DATA_HOME`/`HOME` to anchor it.
    pub fn resolve(replica: Option<&Path>, profile: Option<&str>) -> Result<Profile, PathError> {
        if let Some(path) = replica {
            return Ok(Profile::at_replica(path));
        }
        let env_profile = std::env::var(PROFILE_ENV).ok();
        let name = profile
            .or(env_profile.as_deref().filter(|p| !p.is_empty()))
            .unwrap_or(DEFAULT_PROFILE);
        let (data, state) = base_dirs()?;
        Profile::named(&data, &state, name)
    }

    /// `<data>/iwilldo/<name>/replica.db` and
    /// `<state>/iwilldo/<name>/session.json`.
    ///
    /// # Errors
    /// If `name` isn't a plain name (it must not escape the directories).
    pub fn named(data: &Path, state: &Path, name: &str) -> Result<Profile, PathError> {
        let valid = !name.is_empty()
            && name != "."
            && name != ".."
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            && !(cfg!(windows) && is_windows_reserved(name));
        if !valid {
            return Err(PathError::InvalidProfile(name.to_owned()));
        }
        let dir = data.join("iwilldo").join(name);
        Ok(Profile {
            name: name.to_owned(),
            replica: dir.join(REPLICA_FILE),
            session_file: state.join("iwilldo").join(name).join(SESSION_FILE),
            files_dir: dir,
        })
    }

    /// A profile around an explicit replica file.
    pub fn at_replica(replica: &Path) -> Profile {
        let file = replica
            .file_name()
            .map_or_else(|| REPLICA_FILE.into(), |n| n.to_string_lossy().into_owned());
        let dir = replica
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_path_buf();
        Profile {
            name: replica.to_string_lossy().into_owned(),
            replica: replica.to_path_buf(),
            session_file: dir.join(format!("{file}.session.json")),
            files_dir: dir,
        }
    }

    /// The directory holding the session file (and `session.lock`).
    pub fn session_dir(&self) -> &Path {
        self.session_file
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    }

    /// The directory holding the replica (and `sync.lock`).
    pub fn replica_dir(&self) -> &Path {
        self.replica
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    }
}

/// The replica path for these command-line options (see
/// [`Profile::resolve`]).
///
/// # Errors
/// An invalid profile name, or no `XDG_DATA_HOME`/`HOME` to anchor it.
pub fn replica_path(replica: Option<&Path>, profile: Option<&str>) -> Result<PathBuf, PathError> {
    Profile::resolve(replica, profile).map(|p| p.replica)
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

/// The data and state base directories, from the environment.
#[cfg(not(windows))]
fn base_dirs() -> Result<(PathBuf, PathBuf), PathError> {
    let home = env_path("HOME");
    Ok((
        data_dir(env_path("XDG_DATA_HOME"), home.clone())?,
        state_dir(env_path("XDG_STATE_HOME"), home)?,
    ))
}

/// The data and state base directories, from the environment. `HOME` is
/// ignored: only Unix-like shells on Windows set it, and the profile must
/// not depend on where the app was started.
#[cfg(windows)]
fn base_dirs() -> Result<(PathBuf, PathBuf), PathError> {
    let local = || local_app_data(env_path("LOCALAPPDATA"), env_path("USERPROFILE"));
    let base = |xdg: &str| match env_path(xdg) {
        Some(dir) if dir.is_absolute() => Ok(dir),
        _ => local(),
    };
    Ok((base("XDG_DATA_HOME")?, base("XDG_STATE_HOME")?))
}

/// `%LOCALAPPDATA%` if it is absolute, else `%USERPROFILE%\AppData\Local`.
#[cfg(windows)]
fn local_app_data(
    local_app_data: Option<PathBuf>,
    user_profile: Option<PathBuf>,
) -> Result<PathBuf, PathError> {
    xdg_dir(local_app_data, user_profile, &["AppData", "Local"])
}

/// Names Windows can't have as a directory: a trailing dot is dropped, and
/// a device name (whatever the extension) is the device.
fn is_windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
    };
    name.ends_with('.')
        || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || numbered("COM")
        || numbered("LPT")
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
    xdg_dir(xdg_data_home, home, &[".local", "share"])
}

/// The XDG state dir: `$XDG_STATE_HOME` if it is absolute, else
/// `$HOME/.local/state`.
///
/// # Errors
/// If neither is usable.
pub fn state_dir(
    xdg_state_home: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Result<PathBuf, PathError> {
    xdg_dir(xdg_state_home, home, &[".local", "state"])
}

fn xdg_dir(
    xdg: Option<PathBuf>,
    home: Option<PathBuf>,
    under_home: &[&str],
) -> Result<PathBuf, PathError> {
    match (xdg, home) {
        (Some(xdg), _) if xdg.is_absolute() => Ok(xdg),
        (_, Some(home)) if home.is_absolute() => {
            Ok(under_home.iter().fold(home, |p, part| p.join(part)))
        }
        _ => Err(PathError::NoDataDir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_replica_wins() {
        let p = Profile::resolve(Some(Path::new("/tmp/x.db")), Some("work")).unwrap();
        assert_eq!(p.replica, PathBuf::from("/tmp/x.db"));
        assert_eq!(p.session_file, PathBuf::from("/tmp/x.db.session.json"));
        assert_eq!(p.files_dir, PathBuf::from("/tmp"));
        assert_eq!(p.replica_dir(), Path::new("/tmp"));
        assert_eq!(
            replica_path(Some(Path::new("/tmp/x.db")), None).unwrap(),
            PathBuf::from("/tmp/x.db")
        );
    }

    #[test]
    fn profile_directory_layout() {
        let p = Profile::named(Path::new("/data"), Path::new("/state"), "work").unwrap();
        assert_eq!(p.replica, PathBuf::from("/data/iwilldo/work/replica.db"));
        assert_eq!(
            p.session_file,
            PathBuf::from("/state/iwilldo/work/session.json")
        );
        assert_eq!(p.files_dir, PathBuf::from("/data/iwilldo/work"));
        assert_eq!(p.name, "work");
    }

    #[test]
    fn profile_names_cannot_escape() {
        for bad in ["", ".", "..", "a/b", "../x", "with space"] {
            assert_eq!(
                Profile::named(Path::new("/data"), Path::new("/state"), bad),
                Err(PathError::InvalidProfile(bad.to_owned())),
                "{bad:?}"
            );
        }
        assert!(Profile::named(Path::new("/data"), Path::new("/s"), "my-profile_2.x").is_ok());
    }

    #[test]
    fn windows_device_names() {
        for bad in ["con", "NUL", "aux.work", "com1", "LPT9.x", "work."] {
            assert!(is_windows_reserved(bad), "{bad}");
            assert_eq!(
                Profile::named(Path::new("/data"), Path::new("/s"), bad).is_err(),
                cfg!(windows),
                "{bad}"
            );
        }
        for good in ["default", "console", "com", "com10", "my.con", ".x"] {
            assert!(!is_windows_reserved(good), "{good}");
        }
    }

    // One test sets the environment, so its cases run in sequence.
    #[cfg(windows)]
    #[test]
    fn windows_dirs_come_from_the_environment() {
        let set = |name: &str, value: Option<&str>| {
            // SAFETY: nextest runs each test in its own process.
            match value {
                Some(value) => unsafe { std::env::set_var(name, value) },
                None => unsafe { std::env::remove_var(name) },
            }
        };
        let profile = || Profile::resolve(None, Some("work"));
        set("XDG_DATA_HOME", None);
        set("XDG_STATE_HOME", None);
        set("HOME", Some(r"C:\git-bash-home"));
        set("LOCALAPPDATA", Some(r"C:\Users\u\AppData\Local"));
        set("USERPROFILE", Some(r"D:\u"));
        let p = profile().unwrap();
        let dir = Path::new(r"C:\Users\u\AppData\Local\iwilldo\work");
        assert_eq!(p.replica, dir.join("replica.db"));
        assert_eq!(p.session_file, dir.join("session.json"));
        assert_eq!(p.files_dir, dir);

        set("LOCALAPPDATA", None);
        assert_eq!(
            profile().unwrap().replica,
            Path::new(r"D:\u\AppData\Local\iwilldo\work\replica.db")
        );

        // Absolute XDG paths win; others are ignored.
        set("XDG_DATA_HOME", Some(r"E:\data"));
        set("XDG_STATE_HOME", Some(r"rel\state"));
        let p = profile().unwrap();
        assert_eq!(p.replica, Path::new(r"E:\data\iwilldo\work\replica.db"));
        assert_eq!(
            p.session_file,
            Path::new(r"D:\u\AppData\Local\iwilldo\work\session.json")
        );

        set("USERPROFILE", None);
        assert_eq!(profile(), Err(PathError::NoDataDir));
    }

    // "/xdg" has no drive, so it isn't absolute on Windows; the test above
    // is the counterpart.
    #[cfg(unix)]
    #[test]
    fn xdg_dirs_then_home() {
        assert_eq!(
            data_dir(Some("/xdg".into()), Some("/home/u".into())),
            Ok(PathBuf::from("/xdg"))
        );
        // A relative XDG_DATA_HOME is invalid per the spec and is ignored.
        assert_eq!(
            data_dir(Some("rel".into()), Some("/home/u".into())),
            Ok(PathBuf::from("/home/u/.local/share"))
        );
        assert_eq!(
            state_dir(None, Some("/home/u".into())),
            Ok(PathBuf::from("/home/u/.local/state"))
        );
        assert_eq!(data_dir(None, None), Err(PathError::NoDataDir));
    }
}
