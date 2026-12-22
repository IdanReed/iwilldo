//! The shared-replica test (PLAN §1 "Desktop replica", §6 T1): real
//! processes on one replica file, no server.
//!
//! Process A runs the runtime exactly as the TUI does (`Runtime::start` with
//! a render callback); here that is this test process. Process B is the real
//! `iwilldo add` binary, capturing through `Event::Capture`. A capture by B
//! must reach A's view model within 1 s. A last case runs the real `iwilldo`
//! TUI in a pseudo-terminal as A.

use std::{
    collections::BTreeSet,
    fs::File,
    io::{Read, Write},
    os::fd::{FromRawFd, OwnedFd},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use iwilldo_core::{
    Event, ViewModel,
    event::{AppEvent, NavEvent, PlatformKind, Source},
    view_model::RowKind,
};
use iwilldo_runtime::{Options, Profile, Runtime, SessionStorage, dev::seed_local_space};

const IWILLDO: &str = env!("CARGO_BIN_EXE_iwilldo");
const DEADLINE: Duration = Duration::from_secs(1);

/// A child that can't reach the developer's config, profile or keyring.
fn isolated(cmd: &mut Command, dir: &Path) {
    cmd.env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env_remove("IWILLDO_PROFILE")
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
}

fn add_cmd(replica: &Path, text: &str) -> Command {
    let mut cmd = Command::new(IWILLDO);
    cmd.arg("add")
        .arg(text)
        .arg("--replica")
        .arg(replica)
        .stdin(Stdio::null());
    isolated(&mut cmd, replica.parent().unwrap());
    cmd
}

/// A replica holding one space (as a first sync would leave it).
fn replica(dir: &tempfile::TempDir) -> std::path::PathBuf {
    let replica = dir.path().join("replica.db");
    seed_local_space(&replica, "Personal").unwrap();
    replica
}

/// Process A: the runtime, as the TUI runs it, forwarding renders, with
/// the Inbox source showing.
fn process_a(replica: &Path) -> (Runtime, Receiver<ViewModel>) {
    let (tx, rx) = mpsc::channel();
    let mut options = Options::new(Profile::at_replica(replica), PlatformKind::Tui);
    options.auth.storage = SessionStorage::memory(None);
    let runtime = Runtime::start(options, move |vm| {
        let _ = tx.send(vm);
    })
    .unwrap();
    assert_eq!(runtime.watcher_degraded(), None, "inotify must work here");
    runtime.start_core();
    runtime.send(Event::App(AppEvent::Foreground));
    runtime.send(Event::Nav(NavEvent::SelectSource {
        source: Source::Inbox,
    }));
    runtime.flush();
    (runtime, rx)
}

fn all_titles(vm: &ViewModel) -> BTreeSet<String> {
    vm.sources
        .lists
        .iter()
        .flat_map(|l| l.rows.iter().chain(&l.done))
        .filter(|r| r.kind == RowKind::Task)
        .map(|r| r.title.clone())
        .collect()
}

/// Waits until a render satisfies `done`, or `deadline` passes.
fn wait_for(
    rx: &Receiver<ViewModel>,
    deadline: Instant,
    done: impl Fn(&ViewModel) -> bool,
) -> Option<Instant> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let vm = rx.recv_timeout(left).ok()?;
        if done(&vm) {
            return Some(Instant::now());
        }
    }
}

#[test]
fn iwilldo_add_reaches_a_running_runtime_within_one_second() {
    const RUNS: usize = 20;
    let dir = tempfile::tempdir().unwrap();
    let replica = replica(&dir);
    let (_a, rx) = process_a(&replica);

    let mut latencies = Vec::new();
    for run in 0..RUNS {
        let title = format!("from-b-{run:02}");
        // Half of them also scheduled today: the capture syntax goes through.
        let text = if run % 2 == 0 {
            title.clone()
        } else {
            format!("{title} @today !r")
        };
        let spawned = Instant::now();
        let mut b = add_cmd(&replica, &text).spawn().unwrap();
        let seen = wait_for(&rx, spawned + DEADLINE, |vm| {
            all_titles(vm).contains(&title)
        });
        let status = b.wait().unwrap();
        assert!(status.success(), "run {run}: iwilldo add failed: {status}");
        let seen = seen.unwrap_or_else(|| {
            panic!("run {run}: {title:?} did not reach process A within {DEADLINE:?}")
        });
        latencies.push(seen - spawned);
    }
    let worst = latencies.iter().max().unwrap();
    let mean = latencies.iter().sum::<Duration>() / RUNS as u32;
    eprintln!(
        "shared replica: {RUNS} runs, B spawn -> A view: worst {worst:?}, mean {mean:?}, all {latencies:?}"
    );
}

#[test]
fn iwilldo_add_reports_a_capture_it_cannot_save() {
    let dir = tempfile::tempdir().unwrap();
    // No space yet (signed out, never synced): nowhere to put a task.
    let out = add_cmd(&dir.path().join("replica.db"), "orphan")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("iwilldo: "), "{stderr}");
}

#[test]
fn concurrent_writers_lose_nothing() {
    const ROUNDS: usize = 5;
    const A_WRITES: usize = 30;
    const B_PROCESSES: usize = 6;
    let dir = tempfile::tempdir().unwrap();
    let replica = replica(&dir);
    let (a, rx) = process_a(&replica);
    let a = Arc::new(a);

    let mut expected = BTreeSet::new();
    let mut worst = Duration::ZERO;
    for round in 0..ROUNDS {
        // B processes start first, then A writes in a burst while they run.
        let mut bs: Vec<(String, Child)> = (0..B_PROCESSES)
            .map(|i| {
                let title = format!("b-{round}-{i}");
                let text = if i % 2 == 0 {
                    title.clone()
                } else {
                    format!("{title} @today")
                };
                let child = add_cmd(&replica, &text).spawn().unwrap();
                (title, child)
            })
            .collect();
        let writer = {
            let a = Arc::clone(&a);
            thread::spawn(move || {
                for i in 0..A_WRITES {
                    a.send(Event::Capture {
                        text: format!("a-{round}-{i}"),
                    });
                }
            })
        };
        for (title, child) in &mut bs {
            let status = child.wait().unwrap();
            assert!(status.success(), "{title}: iwilldo add failed: {status}");
            expected.insert(title.clone());
        }
        let all_b_done = Instant::now();
        writer.join().unwrap();
        expected.extend((0..A_WRITES).map(|i| format!("a-{round}-{i}")));

        let seen = wait_for(&rx, all_b_done + DEADLINE, |vm| all_titles(vm) == expected);
        let vm = a.view();
        let seen = seen.unwrap_or_else(|| {
            panic!(
                "round {round}: A's view did not converge within {DEADLINE:?}; missing {:?}",
                expected.difference(&all_titles(&vm)).collect::<Vec<_>>(),
            )
        });
        worst = worst.max(seen - all_b_done);
    }

    // And the file itself holds every write: a fresh process (runtime) loads
    // exactly the expected tasks.
    a.flush();
    let (fresh, _rx) = process_a(&replica);
    assert_eq!(all_titles(&fresh.view()), expected);
    eprintln!(
        "concurrent writers: {ROUNDS} rounds x ({A_WRITES} A writes + {B_PROCESSES} B processes), \
         worst last-B-exit -> A converged: {worst:?}, {} tasks, none lost",
        expected.len()
    );
}

/// A child on a new pseudo-terminal (as its stdin/stdout/stderr), and the
/// master side. crossterm uses stdin directly when it is a tty, so the child
/// needs no controlling terminal.
struct Pty {
    child: Child,
    master: File,
    output: Arc<Mutex<Vec<u8>>>,
}

impl Pty {
    fn spawn(mut cmd: Command, cols: u16, rows: u16) -> Pty {
        let (mut master, mut slave) = (0, 0);
        let size = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty writes two fds into the out-params; the null
        // pointers mean no name and default termios.
        let rc = unsafe {
            libc::openpty(
                &raw mut master,
                &raw mut slave,
                std::ptr::null_mut(),
                std::ptr::null(),
                &raw const size,
            )
        };
        assert_eq!(rc, 0, "openpty: {}", std::io::Error::last_os_error());
        // SAFETY: both fds were just returned by openpty and are owned here.
        let (master, slave) = unsafe { (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        let slave = File::from(slave);
        cmd.stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(slave);
        let child = cmd.spawn().unwrap();
        drop(cmd); // closes our copies of the slave side
        let output = Arc::new(Mutex::new(Vec::new()));
        let mut reader = master.try_clone().unwrap();
        let sink = Arc::clone(&output);
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                sink.lock().unwrap().extend_from_slice(&buf[..n]);
            }
        });
        Pty {
            child,
            master,
            output,
        }
    }

    fn len(&self) -> usize {
        self.output.lock().unwrap().len()
    }

    /// Waits until `needle` shows up in the output written after `from`.
    fn wait_for(&self, from: usize, needle: &str, deadline: Instant) -> Option<Instant> {
        loop {
            {
                let out = self.output.lock().unwrap();
                if out[from.min(out.len())..]
                    .windows(needle.len())
                    .any(|w| w == needle.as_bytes())
                {
                    return Some(Instant::now());
                }
            }
            if Instant::now() > deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn screen_dump(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }
}

#[test]
fn iwilldo_add_reaches_the_real_tui_in_a_pty() {
    const RUNS: usize = 5;
    let dir = tempfile::tempdir().unwrap();
    let replica = replica(&dir);
    let mut tui = Command::new(IWILLDO);
    tui.arg("--replica")
        .arg(&replica)
        .arg("--config")
        .arg(dir.path().join("config.toml"))
        .env("TERM", "xterm-256color");
    isolated(&mut tui, dir.path());
    let mut pty = Pty::spawn(tui, 160, 30);

    // The first frame (the terminal query for keyboard enhancement goes
    // unanswered here and times out, so allow a few seconds).
    assert!(
        pty.wait_for(0, "Personal", Instant::now() + Duration::from_secs(10))
            .is_some(),
        "the TUI never drew: {}",
        pty.screen_dump()
    );

    let mut latencies = Vec::new();
    for run in 0..RUNS {
        // Scheduled today: the plan shows it, whatever source is selected.
        let title = format!("ptyprobe{run:02}");
        let from = pty.len();
        let spawned = Instant::now();
        let status = add_cmd(&replica, &format!("{title} @today"))
            .status()
            .unwrap();
        assert!(status.success());
        let seen = pty
            .wait_for(from, &title, spawned + DEADLINE)
            .unwrap_or_else(|| panic!("run {run}: {title} not drawn within {DEADLINE:?}"));
        latencies.push(seen - spawned);
    }
    pty.master.write_all(b"q").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = pty.child.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "the TUI did not quit on q");
        thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "TUI exit: {status}");
    eprintln!(
        "real TUI in a pty: {RUNS} runs, B spawn -> drawn: worst {:?}, all {latencies:?}",
        latencies.iter().max().unwrap()
    );
}
