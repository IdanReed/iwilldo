//! The CLI subcommands (`iwilldo login`, `add`, `sync`, `status`,
//! `logout`) as real processes on one replica, against testkit's server and
//! dev-oidc (PLAN §5 matrix "Quick capture", "Settings: account", "Sync
//! status, offline queue").

use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use iwilldo_testkit::TestEnv;

const IWILLDO: &str = env!("CARGO_BIN_EXE_iwilldo");

struct Cli {
    dir: tempfile::TempDir,
    replica: PathBuf,
}

impl Cli {
    fn new() -> Cli {
        let dir = tempfile::tempdir().unwrap();
        let replica = dir.path().join("replica.db");
        Cli { dir, replica }
    }

    /// A config file pointing at `server` (debug builds apply it).
    fn config(&self, name: &str, server: &str, issuer: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(
            &path,
            format!("[defaults]\nserver_url = \"{server}\"\nissuer = \"{issuer}\"\n"),
        )
        .unwrap();
        path
    }

    /// `iwilldo <args> --replica R --config C`, isolated from the
    /// developer's config, data, keyring and profile; a debug process
    /// (`IWILLDO_DEBUG=1`, as T1 builds release).
    fn run(&self, config: &Path, args: &[&str], stdin: &str) -> Output {
        let mut cmd = Command::new(IWILLDO);
        cmd.args(args)
            .arg("--replica")
            .arg(&self.replica)
            .arg("--config")
            .arg(config)
            .env("XDG_CONFIG_HOME", self.dir.path().join("config"))
            .env("XDG_DATA_HOME", self.dir.path().join("data"))
            .env("XDG_STATE_HOME", self.dir.path().join("state"))
            .env("IWILLDO_DEBUG", "1")
            .env_remove("IWILLDO_PROFILE")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[track_caller]
fn ok(out: &Output) -> String {
    assert!(out.status.success(), "{:?}: {}", out.status, text(out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[track_caller]
fn fails(out: &Output) -> String {
    assert!(!out.status.success(), "should fail: {}", text(out));
    text(out)
}

#[test]
fn login_add_status_sync_and_logout_against_the_server() {
    let env = TestEnv::start();
    let cli = Cli::new();
    let real = cli.config("real.toml", &env.base_url(), env.oidc.url());
    // A server nobody listens on: the network is down.
    let dead = cli.config("dead.toml", "http://127.0.0.1:9", env.oidc.url());

    // Before signing in.
    let status = ok(&cli.run(&real, &["status"], ""));
    assert!(status.contains("Account   signed out"), "{status}");
    let sync = fails(&cli.run(&real, &["sync"], ""));
    assert!(sync.contains("not signed in"), "{sync}");
    // No space to add to: `add` says so in the same words, on stderr.
    let add = cli.run(&real, &["add", "Buy", "milk"], "");
    fails(&add);
    assert_eq!(text(&add), sync);
    assert!(add.stdout.is_empty(), "{add:?}");

    // `login`: the loopback flow (dev-oidc signs the hinted user in), then
    // the first sync gives alice a space.
    let login = ok(&cli.run(&real, &["login", "--headless", "alice"], ""));
    assert!(
        login.contains("Signed in as alice <alice@example.com>"),
        "{login}"
    );
    let again = ok(&cli.run(&real, &["login", "--headless", "alice"], ""));
    assert!(again.contains("Already signed in"), "{again}");
    let status = ok(&cli.run(&real, &["status"], ""));
    for line in [
        "Account   alice <alice@example.com>".to_owned(),
        format!("Server    {}", env.base_url()),
        "Space     Personal".to_owned(),
        "Pending   nothing waiting to sync".to_owned(),
        "Sync      Synced".to_owned(),
    ] {
        assert!(status.contains(&line), "{line}\n{status}");
    }

    // Offline: the capture waits in the queue, and status says so.
    ok(&cli.run(&dead, &["add", "Buy", "milk", "@today", "!r"], ""));
    let status = ok(&cli.run(&dead, &["status"], ""));
    // (The queue counts the items changed: one task.)
    assert!(
        status.contains("Pending   1 change waiting to sync"),
        "{status}"
    );
    assert!(status.contains("Offline"), "{status}");
    let sync = fails(&cli.run(&dead, &["sync"], ""));
    assert!(sync.contains("Offline"), "{sync}");

    // Online again: `sync` sends it.
    let sync = ok(&cli.run(&real, &["sync"], ""));
    assert!(sync.contains("Synced"), "{sync}");
    let status = ok(&cli.run(&real, &["status"], ""));
    assert!(
        status.contains("Pending   nothing waiting to sync"),
        "{status}"
    );
    // Another device of alice's sees it.
    let phone = env.device("alice", "phone");
    assert!(
        phone.all_titles().contains("Buy milk"),
        "{:?}",
        phone.all_titles()
    );

    // `logout` asks first (the core's confirmation, answered on stdin).
    let no = fails(&cli.run(&real, &["logout"], "n\n"));
    assert!(no.contains("Sign out?"), "{no}");
    assert!(ok(&cli.run(&real, &["status"], "")).contains("alice"));
    let bye = ok(&cli.run(&real, &["logout", "--yes"], ""));
    assert!(bye.contains("Signed out"), "{bye}");
    let status = ok(&cli.run(&real, &["status"], ""));
    assert!(status.contains("signed out"), "{status}");
    // The replica was wiped with the session: nothing is waiting.
    assert!(status.contains("Pending   nothing waiting"), "{status}");
    let add = fails(&cli.run(&real, &["add", "Buy", "milk"], ""));
    assert!(add.contains("not signed in (iwilldo login)"), "{add}");
}

/// `iwilldo keys` lists the keymap of the given config; `--server` needs a
/// debug build (or IWILLDO_DEBUG=1).
#[test]
fn keys_and_the_debug_guard() {
    let cli = Cli::new();
    let config = cli.dir.path().join("keys.toml");
    std::fs::write(&config, "[keymap]\nz = \"toggle_done\"\nbogus = 1\n").unwrap();
    let out = cli.run(&config, &["keys"], "");
    let listing = ok(&out);
    let done = listing
        .lines()
        .find(|l| l.starts_with("toggle_done"))
        .unwrap();
    assert!(done.contains("Space / z"), "{done}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("bogus"),
        "config problems go to stderr"
    );

    let mut cmd = Command::new(IWILLDO);
    cmd.args(["login", "--server", "http://x", "--issuer", "http://y"])
        .arg("--replica")
        .arg(&cli.replica)
        .env("XDG_CONFIG_HOME", cli.dir.path().join("config"))
        .env("XDG_STATE_HOME", cli.dir.path().join("state"))
        .env_remove("IWILLDO_DEBUG")
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
    let out = cmd.output().unwrap();
    if cfg!(debug_assertions) {
        // Debug test builds may change the server: it just isn't there.
        assert!(!out.status.success());
    } else {
        assert!(text(&out).contains("debug builds"), "{}", text(&out));
    }
}
