//! The shared-replica test (PLAN §1 "Desktop replica", §6 T1): real
//! processes on one replica file, no server.
//!
//! Process A runs the runtime exactly as the TUI does (`Runtime::start` with
//! a render callback); here that is this test process. Process B is the real
//! `iwilldo add` binary, capturing through `Event::Capture`. A capture by B
//! must reach A's view model within 1 s. A last case runs the real `iwilldo`
//! TUI in a pseudo-terminal as A.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    io::Write,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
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

#[cfg_attr(unix, path = "pty/unix.rs")]
#[cfg_attr(windows, path = "pty/windows.rs")]
mod pty;
use pty::Pty;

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

        let last = RefCell::new(BTreeSet::new());
        let seen = wait_for(&rx, all_b_done + DEADLINE, |vm| {
            let mut last = last.borrow_mut();
            *last = all_titles(vm);
            *last == expected
        });
        let seen = seen.unwrap_or_else(|| {
            // Late or lost? It fails either way; the message says which.
            let late = wait_for(&rx, all_b_done + 10 * DEADLINE, |vm| {
                all_titles(vm) == expected
            });
            panic!(
                "round {round}: A's view did not converge within {DEADLINE:?}; missing then {:?}, \
                 at last {:?}, converged after {:?}",
                expected.difference(&last.borrow()).collect::<Vec<_>>(),
                expected
                    .difference(&all_titles(&a.view()))
                    .collect::<Vec<_>>(),
                late.map(|at| at - all_b_done),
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

/// On a truecolor terminal the `System` theme is the side of the terminal's
/// own background, which the TUI asks for before it draws.
#[cfg(unix)]
#[test]
fn the_real_tui_takes_the_terminals_side() {
    use iwilldo_core::palette;

    for (reply, dark) in [("ffff/ffff/ffff", false), ("1e1e/1e1e/1e1e", true)] {
        let dir = tempfile::tempdir().unwrap();
        let replica = replica(&dir);
        let mut tui = Command::new(IWILLDO);
        tui.arg("--replica")
            .arg(&replica)
            .arg("--config")
            .arg(dir.path().join("config.toml"))
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor");
        isolated(&mut tui, dir.path());
        let mut pty = Pty::spawn(tui, 160, 30);
        let end = Instant::now() + Duration::from_secs(10);
        assert!(pty.wait_for(0, "\x1b]11;?", end).is_some(), "never asked");
        let reply = format!("\x1b]11;rgb:{reply}\x1b\\\x1b[?62c");
        pty.master.write_all(reply.as_bytes()).unwrap();
        // The tree's shade, as the terminal gets it.
        let tree = palette::palette(palette::default_name(dark)).tree;
        let rgb: Vec<u8> = (1..6)
            .step_by(2)
            .map(|i| u8::from_str_radix(&tree[i..i + 2], 16).unwrap())
            .collect();
        let shade = format!("48;2;{};{};{}", rgb[0], rgb[1], rgb[2]);
        let drawn = pty.wait_for(0, &shade, end);
        let _ = pty.child.kill();
        let _ = pty.child.wait();
        assert!(drawn.is_some(), "no {shade}: {}", pty.screen_dump());
    }
}

/// `iwilldo add` without a text, in a real terminal: with nothing to add to
/// it says so and leaves without drawing; signed out but with its data, it
/// takes the line and saves it.
#[cfg(unix)]
#[test]
fn the_quick_add_line_needs_a_space() {
    fn popup(replica: &Path) -> Pty {
        let mut cmd = Command::new(IWILLDO);
        cmd.arg("add")
            .arg("--replica")
            .arg(replica)
            .env("TERM", "xterm")
            .env_remove("COLORTERM");
        isolated(&mut cmd, replica.parent().unwrap());
        Pty::spawn(cmd, 80, 24)
    }
    fn exit(pty: &mut Pty) -> std::process::ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = pty.child.try_wait().unwrap() {
                return status;
            }
            if Instant::now() > deadline {
                let _ = pty.child.kill();
                panic!("still running: {}", pty.screen_dump());
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    let soon = || Instant::now() + Duration::from_secs(10);

    let empty = tempfile::tempdir().unwrap();
    let mut pty = popup(&empty.path().join("replica.db"));
    assert_eq!(exit(&mut pty).code(), Some(1));
    let said = pty.wait_for(0, "not signed in (iwilldo login)", soon());
    assert!(said.is_some(), "{}", pty.screen_dump());
    // Not even the alternate screen.
    assert!(!pty.screen_dump().contains("\x1b[?1049h"));

    let dir = tempfile::tempdir().unwrap();
    let replica = replica(&dir);
    let mut pty = popup(&replica);
    let drawn = pty.wait_for(0, "Quick add", soon());
    assert!(drawn.is_some(), "{}", pty.screen_dump());
    pty.master.write_all(b"Buy milk\r").unwrap();
    assert!(exit(&mut pty).success(), "{}", pty.screen_dump());
    let (_a, rx) = process_a(&replica);
    let seen = wait_for(&rx, soon(), |vm| all_titles(vm).contains("Buy milk"));
    assert!(seen.is_some(), "the task wasn't saved");
}
