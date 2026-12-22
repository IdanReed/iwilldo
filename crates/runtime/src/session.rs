//! Where the desktop keeps the OIDC session (PLAN §4 "Desktop login"): the
//! Secret Service keyring when one is running, else a 0600 file under
//! `$XDG_STATE_HOME/iwilldo/<profile>/`.
//!
//! The keyring is reached through `secret-tool` (libsecret's CLI, on the
//! wrapped binaries' `PATH`), so the runtime links no D-Bus stack. Entries
//! carry `application=iwilldo profile=<profile>`. A keyring that is absent,
//! locked past the timeout, or failing falls back to the file; storing in
//! the keyring removes the file, so only one copy exists.
//!
//! On Windows there is no keyring step: the file, under
//! `%LOCALAPPDATA%\iwilldo\<profile>\`, holds the session encrypted with
//! DPAPI for the signed-in Windows user, never in plain text.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use iwilldo_core::effects::AuthSession;

/// How long a `secret-tool` call may take (an unlock prompt included).
pub const KEYRING_TIMEOUT: Duration = Duration::from_secs(30);

/// Where sessions are kept.
#[derive(Clone, Debug)]
pub enum SessionStorage {
    /// The keyring when one is running, else the file.
    Auto { file: PathBuf, keyring: Keyring },
    /// Only the 0600 file.
    File(PathBuf),
    /// In memory (tests, headless devices); may start with a session.
    Memory(Arc<Mutex<Option<AuthSession>>>),
}

impl SessionStorage {
    /// A memory store holding `session`.
    pub fn memory(session: Option<AuthSession>) -> SessionStorage {
        SessionStorage::Memory(Arc::new(Mutex::new(session)))
    }

    /// The stored session, if any.
    ///
    /// # Errors
    /// If the file exists but can't be read or parsed.
    pub fn load(&self) -> Result<Option<AuthSession>, String> {
        match self {
            SessionStorage::Auto { file, keyring } => {
                if let Ok(Some(secret)) = keyring.lookup()
                    && let Ok(session) = serde_json::from_str(&secret)
                {
                    return Ok(Some(session));
                }
                read_file(file)
            }
            SessionStorage::File(file) => read_file(file),
            SessionStorage::Memory(cell) => Ok(cell.lock().map_err(|e| e.to_string())?.clone()),
        }
    }

    /// Keeps `session`, replacing any other.
    ///
    /// # Errors
    /// If neither the keyring nor the file could take it.
    pub fn store(&self, session: &AuthSession) -> Result<(), String> {
        let json = serde_json::to_string(session).map_err(|e| e.to_string())?;
        match self {
            SessionStorage::Auto { file, keyring } => {
                if keyring.store(&json).is_ok() {
                    remove_file(file)
                } else {
                    write_file(file, &json)
                }
            }
            SessionStorage::File(file) => write_file(file, &json),
            SessionStorage::Memory(cell) => {
                *cell.lock().map_err(|e| e.to_string())? = Some(session.clone());
                Ok(())
            }
        }
    }

    /// Forgets the session everywhere it may be.
    ///
    /// # Errors
    /// If the file exists but can't be removed.
    pub fn clear(&self) -> Result<(), String> {
        match self {
            SessionStorage::Auto { file, keyring } => {
                let _ = keyring.clear();
                remove_file(file)
            }
            SessionStorage::File(file) => remove_file(file),
            SessionStorage::Memory(cell) => {
                *cell.lock().map_err(|e| e.to_string())? = None;
                Ok(())
            }
        }
    }
}

/// The Secret Service, through `secret-tool`.
#[derive(Clone, Debug)]
pub struct Keyring {
    /// `secret-tool`, or a stand-in (tests).
    pub program: PathBuf,
    pub profile: String,
}

/// Why the keyring didn't answer.
#[derive(Debug, PartialEq, Eq)]
pub enum KeyringError {
    /// No session bus, no `secret-tool`, or no Secret Service on the bus.
    Unavailable(String),
    TimedOut,
}

impl Keyring {
    /// The keyring entry for `profile`, via `secret-tool` on `PATH`.
    pub fn new(profile: &str) -> Keyring {
        Keyring {
            program: PathBuf::from("secret-tool"),
            profile: profile.to_owned(),
        }
    }

    fn attributes(&self) -> [&str; 4] {
        ["application", "iwilldo", "profile", &self.profile]
    }

    fn usable(&self) -> Result<(), KeyringError> {
        if cfg!(windows) {
            return Err(KeyringError::Unavailable(
                "no Secret Service on Windows".into(),
            ));
        }
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            return Err(KeyringError::Unavailable("no session bus".into()));
        }
        Ok(())
    }

    /// The stored secret; `Ok(None)` when the keyring has no entry.
    ///
    /// # Errors
    /// If the keyring isn't usable.
    pub fn lookup(&self) -> Result<Option<String>, KeyringError> {
        self.usable()?;
        let mut args = vec!["lookup"];
        args.extend(self.attributes());
        let out = run(&self.program, &args, None)?;
        match out {
            (true, stdout, _) if !stdout.is_empty() => Ok(Some(stdout)),
            (_, _, stderr) if stderr.trim().is_empty() => Ok(None),
            (_, _, stderr) => Err(KeyringError::Unavailable(stderr.trim().to_owned())),
        }
    }

    /// Stores `secret`.
    ///
    /// # Errors
    /// If the keyring isn't usable or refused it.
    pub fn store(&self, secret: &str) -> Result<(), KeyringError> {
        self.usable()?;
        let label = format!("IWillDo session ({})", self.profile);
        let label_arg = format!("--label={label}");
        let mut args = vec!["store", label_arg.as_str()];
        args.extend(self.attributes());
        match run(&self.program, &args, Some(secret))? {
            (true, _, _) => Ok(()),
            (false, _, stderr) => Err(KeyringError::Unavailable(stderr.trim().to_owned())),
        }
    }

    /// Removes the entry.
    ///
    /// # Errors
    /// If the keyring isn't usable.
    pub fn clear(&self) -> Result<(), KeyringError> {
        self.usable()?;
        let mut args = vec!["clear"];
        args.extend(self.attributes());
        run(&self.program, &args, None).map(|_| ())
    }
}

/// Runs `program args`, feeding `stdin`; `(success, stdout, stderr)`.
fn run(
    program: &Path,
    args: &[&str],
    stdin: Option<&str>,
) -> Result<(bool, String, String), KeyringError> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| KeyringError::Unavailable(format!("{}: {e}", program.display())))?;
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let _ = pipe.write_all(text.as_bytes());
    }
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let readers = (
        thread::spawn(move || read_all(stdout.as_mut())),
        thread::spawn(move || read_all(stderr.as_mut())),
    );
    let deadline = Instant::now() + KEYRING_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(KeyringError::TimedOut);
            }
        }
    };
    let out = readers.0.join().unwrap_or_default();
    let err = readers.1.join().unwrap_or_default();
    Ok((status.success(), out, err))
}

fn read_all(pipe: Option<&mut impl Read>) -> String {
    let mut text = String::new();
    if let Some(pipe) = pipe {
        let _ = pipe.read_to_string(&mut text);
    }
    text
}

fn read_file(file: &Path) -> Result<Option<AuthSession>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => open_sealed(text)
            .and_then(|json| serde_json::from_str(&json).map_err(|e| e.to_string()))
            .map(Some)
            .map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// The session JSON in a session file's `text`.
#[cfg(not(windows))]
fn open_sealed(text: String) -> Result<String, String> {
    Ok(text)
}

/// The session JSON in a session file's `text`, decrypted. The file is
/// `{"protected":"dpapi","data":"<base64>"}`; anything else is refused.
#[cfg(windows)]
fn open_sealed(text: String) -> Result<String, String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let sealed: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let data = match (sealed["protected"].as_str(), sealed["data"].as_str()) {
        (Some("dpapi"), Some(data)) => STANDARD.decode(data).map_err(|e| e.to_string())?,
        _ => return Err("not an encrypted session".into()),
    };
    let plain = crate::windows::unprotect(&data)
        .map_err(|e| format!("Windows can't decrypt the session: {e}"))?;
    String::from_utf8(plain).map_err(|e| e.to_string())
}

/// Writes `text` to `file` atomically, encrypted for the signed-in user.
#[cfg(windows)]
fn write_file(file: &Path, text: &str) -> Result<(), String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let err = |e: std::io::Error| format!("{}: {e}", file.display());
    let data = STANDARD.encode(crate::windows::protect(text.as_bytes()).map_err(err)?);
    let sealed = serde_json::json!({"protected": "dpapi", "data": data}).to_string();
    if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(err)?;
    }
    let tmp = file.with_extension("json.tmp");
    {
        let mut out = std::fs::File::create(&tmp).map_err(err)?;
        out.write_all(sealed.as_bytes()).map_err(err)?;
        out.sync_all().map_err(err)?;
    }
    // A virus scanner or the search indexer may hold either file for a
    // moment, which refuses the rename.
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, file) {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && tries < 20 => {
                tries += 1;
                thread::sleep(Duration::from_millis(25));
            }
            result => return result.map_err(err),
        }
    }
}

/// Writes `text` to `file` atomically with mode 0600 (its directory 0700).
#[cfg(not(windows))]
fn write_file(file: &Path, text: &str) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    let err = |e: std::io::Error| format!("{}: {e}", file.display());
    if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(err)?;
    }
    let tmp = file.with_extension("json.tmp");
    {
        let mut out = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(err)?;
        // An old temp file keeps its mode: make sure.
        out.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(err)?;
        out.write_all(text.as_bytes()).map_err(err)?;
        out.sync_all().map_err(err)?;
    }
    std::fs::rename(&tmp, file).map_err(err)
}

fn remove_file(file: &Path) -> Result<(), String> {
    match std::fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn session(token: &str) -> AuthSession {
        AuthSession {
            issuer: "http://127.0.0.1:1/application/o/iwilldo/".into(),
            client_id: "iwilldo".into(),
            token_endpoint: "http://127.0.0.1:1/application/o/token/".into(),
            access_token: token.into(),
            refresh_token: "r".into(),
            expires_at: 1_800_000_000_000,
            subject: "alice".into(),
            username: "alice".into(),
            email: "alice@example.com".into(),
        }
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(windows)]
    #[test]
    fn the_file_is_encrypted_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir
            .path()
            .join("iwilldo")
            .join("default")
            .join("session.json");
        let storage = SessionStorage::Auto {
            file: file.clone(),
            keyring: Keyring::new("default"),
        };
        assert_eq!(storage.load(), Ok(None));
        storage.store(&session("a-secret-token")).unwrap();
        let on_disk = std::fs::read_to_string(&file).unwrap();
        for part in ["a-secret-token", "alice", "token"] {
            assert!(!on_disk.contains(part), "{part} is readable in {on_disk}");
        }
        assert!(!file.with_extension("json.tmp").exists());
        assert_eq!(storage.load(), Ok(Some(session("a-secret-token"))));
        storage.store(&session("a2")).unwrap();
        assert_eq!(storage.load(), Ok(Some(session("a2"))));
        storage.clear().unwrap();
        assert!(!file.exists());
        assert_eq!(storage.load(), Ok(None));
        storage.clear().unwrap();

        // Damaged, unprotected or someone else's: an error naming the file.
        let plain = serde_json::to_string(&session("p")).unwrap();
        for bad in [
            "not json",
            &plain,
            r#"{"protected":"rot13","data":""}"#,
            r#"{"protected":"dpapi","data":"bm90IHNlYWxlZA=="}"#,
        ] {
            std::fs::write(&file, bad).unwrap();
            assert!(
                storage.load().unwrap_err().contains("session.json"),
                "{bad}"
            );
        }
        // Signing in again replaces it.
        storage.store(&session("a3")).unwrap();
        assert_eq!(storage.load(), Ok(Some(session("a3"))));
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/iwilldo/default/session.json");
        let storage = SessionStorage::File(file.clone());
        assert_eq!(storage.load(), Ok(None));
        storage.store(&session("a1")).unwrap();
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(file.parent().unwrap()), 0o700);
        assert_eq!(storage.load(), Ok(Some(session("a1"))));
        storage.store(&session("a2")).unwrap();
        assert_eq!(storage.load(), Ok(Some(session("a2"))));
        storage.clear().unwrap();
        assert!(!file.exists());
        assert_eq!(storage.load(), Ok(None));
        storage.clear().unwrap();

        std::fs::write(&file, "not json").unwrap();
        assert!(storage.load().unwrap_err().contains("session.json"));
    }

    #[test]
    fn memory_storage_starts_with_a_session() {
        let storage = SessionStorage::memory(Some(session("m")));
        assert_eq!(storage.load(), Ok(Some(session("m"))));
        storage.clear().unwrap();
        assert_eq!(storage.load(), Ok(None));
    }

    /// A stand-in `secret-tool` keeping secrets in files under its dir.
    #[cfg(unix)]
    fn fake_secret_tool(dir: &Path, works: bool) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let program = dir.join("secret-tool");
        let body = if works {
            r#"#!/bin/sh
store="$(dirname "$0")/keyring"
mkdir -p "$store"
cmd=$1; shift
case "$cmd" in
  store) shift; cat > "$store/$4" ;;
  lookup) [ -f "$store/$4" ] && cat "$store/$4" || exit 1 ;;
  clear) rm -f "$store/$4" ;;
esac
"#
        } else {
            "#!/bin/sh\necho 'The name org.freedesktop.secrets was not provided by any .service files' >&2\nexit 1\n"
        };
        std::fs::write(&program, body).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    // One test touches DBUS_SESSION_BUS_ADDRESS, so the keyring cases run in
    // sequence inside it.
    #[cfg(unix)]
    #[test]
    fn the_keyring_is_preferred_and_the_file_is_the_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.json");
        let auto = |program: PathBuf| SessionStorage::Auto {
            file: file.clone(),
            keyring: Keyring {
                program,
                profile: "work".into(),
            },
        };
        // SAFETY: nextest runs each test in its own process.
        unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent") };

        // A working keyring takes the session; no file is written.
        let good = auto(fake_secret_tool(&dir.path().join("good"), true));
        good.store(&session("k1")).unwrap();
        assert!(!file.exists());
        assert!(dir.path().join("good/keyring/work").exists());
        assert_eq!(good.load(), Ok(Some(session("k1"))));

        // A keyring without a Secret Service: the file.
        let missing = auto(fake_secret_tool(&dir.path().join("bad"), false));
        missing.store(&session("f1")).unwrap();
        assert_eq!(mode(&file), 0o600);
        assert_eq!(missing.load(), Ok(Some(session("f1"))));
        assert_eq!(
            Keyring {
                program: dir.path().join("bad/secret-tool"),
                profile: "work".into()
            }
            .lookup(),
            Err(KeyringError::Unavailable(
                "The name org.freedesktop.secrets was not provided by any .service files".into()
            ))
        );

        // Moving back to the keyring removes the file copy.
        good.store(&session("k2")).unwrap();
        assert!(!file.exists());
        assert_eq!(good.load(), Ok(Some(session("k2"))));
        good.clear().unwrap();
        assert_eq!(good.load(), Ok(None));

        // No session bus at all: straight to the file, secret-tool unused.
        unsafe { std::env::remove_var("DBUS_SESSION_BUS_ADDRESS") };
        good.store(&session("f2")).unwrap();
        assert!(file.exists());
        assert!(!dir.path().join("good/keyring/work").exists());
        assert_eq!(good.load(), Ok(Some(session("f2"))));
    }
}
