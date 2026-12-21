//! The admin commands, through the real binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use iwilldo_domain::Id;
use iwilldo_server::auth::token_hash;
use iwilldo_store::ServerStore;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_iwilldo-server"))
}

fn run(data_dir: &Path, args: &[&str]) -> Output {
    bin()
        .args(args)
        .env("IWILLDO_DATA_DIR", data_dir)
        .env_remove("IWILLDO_TZ")
        .output()
        .unwrap()
}

fn ok(data_dir: &Path, args: &[&str]) -> String {
    let out = run(data_dir, args);
    assert!(
        out.status.success(),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn db(data_dir: &Path) -> PathBuf {
    data_dir.join("iwilldo.db")
}

/// A database with one user (and a space), as a running server leaves it.
fn seeded(dir: &Path) -> (Id, Id) {
    let mut store = ServerStore::open(&db(dir)).unwrap();
    let user = store
        .upsert_user("sub-alice", "alice", "alice@example.com", true)
        .unwrap();
    let space = store.create_space(user.id, "Home").unwrap();
    (user.id, space.id)
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/wbd")
        .join(name)
}

#[test]
fn version_and_help() {
    let out = bin().arg("--version").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("iwilldo-server "));
    let out = bin().arg("--help").output().unwrap();
    let help = String::from_utf8_lossy(&out.stdout);
    for command in [
        "serve",
        "healthcheck",
        "import-wbd",
        "reset-dataset",
        "rotate-server-id",
        "agent",
    ] {
        assert!(help.contains(command), "{command} missing from\n{help}");
    }
    let out = bin().arg("frobnicate").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn commands_refuse_a_missing_database() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &["rotate-server-id"][..],
        &["reset-dataset"],
        &[
            "agent",
            "list",
            "--user",
            "0192a3b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b",
        ],
        &["agent", "revoke", "0192a3b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b"],
    ] {
        let out = run(dir.path(), args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("no database"));
    }
    assert!(!db(dir.path()).exists(), "nothing was created");
}

#[test]
fn rotate_server_id() {
    let dir = tempfile::tempdir().unwrap();
    seeded(dir.path());
    let before = ServerStore::open(&db(dir.path()))
        .unwrap()
        .server_id()
        .unwrap();
    let out = ok(dir.path(), &["rotate-server-id"]);
    let after = ServerStore::open(&db(dir.path()))
        .unwrap()
        .server_id()
        .unwrap();
    assert_ne!(before, after);
    assert!(out.contains(&format!("{before} -> {after}")), "{out}");
}

#[test]
fn reset_dataset_empties_the_spaces_but_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let (user, space) = seeded(dir.path());
    let before = {
        let mut store = ServerStore::open(&db(dir.path())).unwrap();
        let writes = iwilldo_domain::ops::ensure_inbox(&iwilldo_domain::SpaceData::new(space), 1);
        let hlc = iwilldo_sync::Hlc {
            wall_ms: 1,
            counter: 0,
            node: 1,
        };
        let changes: Vec<_> = writes
            .into_iter()
            .map(|w| iwilldo_sync::Change::stamp(w, hlc))
            .collect();
        store.apply_server_changes(space, &changes).unwrap();
        store.dataset_id().unwrap()
    };

    // --data-dir wins over IWILLDO_DATA_DIR.
    let out = bin()
        .args(["reset-dataset", "--data-dir", dir.path().to_str().unwrap()])
        .env("IWILLDO_DATA_DIR", "/nonexistent")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = String::from_utf8(out.stdout).unwrap();
    let store = ServerStore::open(&db(dir.path())).unwrap();
    let after = store.dataset_id().unwrap();
    assert_ne!(before, after);
    assert!(out.contains(&after), "{out}");
    // Emptied, then the inbox written again at once (F2): a device pulling
    // the new dataset gets it.
    let data = store.space_replica(space).unwrap().materialize();
    assert!(data.inbox().is_some());
    assert_eq!(data.projects.len(), 1);
    assert_eq!(data.sections.len(), 1);
    assert!(data.tasks.is_empty());
    assert_eq!(store.spaces_of(user).unwrap().len(), 1);
}

#[test]
fn agents_are_created_listed_and_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let (user, _) = seeded(dir.path());
    let user = user.to_string();
    let out = ok(
        dir.path(),
        &["agent", "create", "--user", &user, "Claude Code"],
    );
    let token = out
        .lines()
        .find_map(|l| l.strip_prefix("token: "))
        .expect("the token is printed")
        .to_owned();
    assert!(token.starts_with("iwd_"));
    let store = ServerStore::open(&db(dir.path())).unwrap();
    let agent = store.agent_by_token(&token_hash(&token)).unwrap().unwrap();
    assert_eq!(agent.name, "Claude Code");
    assert_eq!(agent.user.to_string(), user);

    let listed = ok(dir.path(), &["agent", "list", "--user", &user]);
    assert!(
        listed.contains(&agent.id.to_string()) && listed.contains("live"),
        "{listed}"
    );

    ok(dir.path(), &["agent", "revoke", &agent.id.to_string()]);
    assert!(store.agent_by_token(&token_hash(&token)).unwrap().is_none());
    let listed = ok(dir.path(), &["agent", "list", "--user", &user]);
    assert!(listed.contains("revoked"), "{listed}");

    // An unknown user, a bad id, an empty name.
    let nobody = "0192a3b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b";
    assert_eq!(
        run(dir.path(), &["agent", "create", "--user", nobody, "x"])
            .status
            .code(),
        Some(1)
    );
    // Not a UUID: a username, and there is no "nope".
    assert_eq!(
        run(dir.path(), &["agent", "create", "--user", "nope", "x"])
            .status
            .code(),
        Some(1)
    );
    // By username (F2).
    let out = ok(dir.path(), &["agent", "create", "--user", "alice", "Agent"]);
    assert!(out.contains(&format!("for user {user}")), "{out}");
    let listed = ok(dir.path(), &["agent", "list", "--user", "alice"]);
    assert!(listed.contains("Agent\t"), "{listed}");
    assert_eq!(
        run(dir.path(), &["agent", "create", "--user", &user, " "])
            .status
            .code(),
        Some(2)
    );
}

/// `import-wbd` on a dump the pinned fork wrote: the report, the legacy
/// archive, a new dataset, and the fork's agent token still works.
#[test]
fn import_wbd_replaces_the_data_and_writes_the_archive() {
    let dir = tempfile::tempdir().unwrap();
    let (alice, _) = seeded(dir.path());
    let before = ServerStore::open(&db(dir.path()))
        .unwrap()
        .dataset_id()
        .unwrap();
    let archive = dir.path().join("legacy-archive");
    let dump = fixture("m1-shared");
    let out = ok(
        dir.path(),
        &[
            "import-wbd",
            dump.to_str().unwrap(),
            "--archive",
            archive.to_str().unwrap(),
            "--tz",
            "Asia/Jerusalem",
        ],
    );
    assert!(out.contains("Imported into"), "{out}");
    assert!(archive.join("README.md").is_file());
    let store = ServerStore::open(&db(dir.path())).unwrap();
    let after = store.dataset_id().unwrap();
    assert_ne!(before, after);
    assert!(out.contains(&after));
    assert!(
        store.user(alice).unwrap().is_none(),
        "everything was replaced"
    );
    // The fork's agent tokens carry over as hashes: Claude Code's token
    // keeps working without a re-mint.
    let fork = iwilldo_migrate::WbdDump::open(&dump).unwrap();
    let agent_tokens: Vec<_> = fork
        .main
        .tokens
        .iter()
        .filter(|t| t.agent_id.is_some())
        .collect();
    assert!(!agent_tokens.is_empty());
    let mut live = 0;
    for t in agent_tokens {
        if let Some(agent) = store.agent_by_token(&token_hash(&t.id)).unwrap() {
            assert_eq!(Some(agent.id.to_string()), t.agent_id);
            live += 1;
        }
    }
    assert!(live >= 4, "{live} live agent tokens");

    // The archive must be new: a second import into it is refused before
    // anything is replaced.
    let out = run(
        dir.path(),
        &[
            "import-wbd",
            dump.to_str().unwrap(),
            "--archive",
            archive.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("nothing was imported"));
    assert_eq!(
        ServerStore::open(&db(dir.path()))
            .unwrap()
            .dataset_id()
            .unwrap(),
        after
    );

    let out = run(
        dir.path(),
        &["import-wbd", "/nonexistent", "--archive", "/tmp/x"],
    );
    assert_eq!(out.status.code(), Some(1));
    let out = run(
        dir.path(),
        &[
            "import-wbd",
            dump.to_str().unwrap(),
            "--archive",
            "/tmp/x",
            "--tz",
            "Mars/Base",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn serve_needs_its_configuration_and_healthcheck_its_address() {
    let dir = tempfile::tempdir().unwrap();
    let out = bin()
        .env_clear()
        .env("IWILLDO_DATA_DIR", dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("IWILLDO_OIDC_AUDIENCE"));
    let out = bin()
        .args(["healthcheck", "not-an-address"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = free.local_addr().unwrap().to_string();
    drop(free);
    let out = bin().args(["healthcheck", &addr]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
}
