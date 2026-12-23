//! `iwilldo-e2e`: T3's multi-device sync e2e (PLAN §6, §9 M4; docs/e2e.md).
//!
//! One server and dev-oidc (in process, the real code), and five
//! participants editing one space:
//!
//! - `laptop` and `bob`: testkit devices (the runtime and the real core);
//!   bob is invited into alice's space;
//! - `tui`: the real `iwilldo` binary in a pseudo-terminal, driven by keys;
//! - `gui`: the real `iwilldo-desktop` under a headless sway, driven with
//!   real Wayland input through wayvnc;
//! - `android`: the real app on an emulator (`MultiDeviceE2eTest`).
//!
//! Each creates tasks, then edits others' (toggle, move across days,
//! trash and restore, a template's rule); live updates (the event stream)
//! must reach every other participant within the bound; at the end every
//! replica, read from its file, equals the server's registers and shows
//! the plan's final state, with nothing left to send.
//!
//! Configured by the environment (`nix/e2e.nix` sets it): `IWILLDO_E2E_OUT`
//! (logs), `IWILLDO_E2E_TUI` (the `iwilldo` binary), `IWILLDO_E2E_GUI` (the
//! `iwilldo-desktop` binary) with `IWILLDO_E2E_VNC` (wayvnc's port; sway's
//! `WAYLAND_DISPLAY`/`SWAYSOCK` inherited), `IWILLDO_E2E_ADB` and
//! `IWILLDO_E2E_SERIAL` (the emulator; the APKs installed),
//! `IWILLDO_E2E_BOUND_MS` (default 3000). `IWILLDO_E2E_ONLY=laptop,bob,tui`
//! runs a subset while iterating (the report says so; T3 runs all).

mod android;
mod gui;
mod plan;
mod pointer;
mod pty;
mod screen;
mod tui;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    process::ExitCode,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use iwilldo_domain::{LocalDate, SpaceData, SpaceId};
use iwilldo_testkit::{Device, TestEnv, daily, proxy::Proxy};

use crate::{
    android::Android,
    gui::Gui,
    plan::{ANDROID, BOB, Days, Edit, GUI, LAPTOP, MARKER, TEMPLATE, TUI},
    tui::Tui,
};

/// Phase-1 tasks (and the template's instance) everyone must see.
fn phase1_titles(parts: &[&str]) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for who in [LAPTOP, BOB, TUI, GUI, ANDROID] {
        if parts.contains(&who) {
            for t in plan::tasks_of(who) {
                out.push((who_static(who), t.to_owned()));
            }
        }
    }
    if parts.contains(&LAPTOP) {
        out.push((LAPTOP, TEMPLATE.to_owned()));
    }
    out
}

fn who_static(who: &str) -> &'static str {
    [LAPTOP, BOB, TUI, GUI, ANDROID]
        .into_iter()
        .find(|w| *w == who)
        .expect("a participant")
}

struct Config {
    out: PathBuf,
    tui: Option<PathBuf>,
    gui: Option<(PathBuf, u16)>,
    android: Option<(PathBuf, String)>,
    bound: Duration,
    only: Option<Vec<String>>,
}

impl Config {
    fn from_env() -> Result<Config, String> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let only =
            var("IWILLDO_E2E_ONLY").map(|v| v.split(',').map(str::to_owned).collect::<Vec<_>>());
        let wanted = |who: &str| only.as_ref().is_none_or(|o| o.iter().any(|w| w == who));
        let out = var("IWILLDO_E2E_OUT").map_or_else(
            || std::env::temp_dir().join(format!("iwilldo-e2e-{}", std::process::id())),
            PathBuf::from,
        );
        let tui = if wanted(TUI) {
            Some(PathBuf::from(
                var("IWILLDO_E2E_TUI").ok_or("IWILLDO_E2E_TUI is not set")?,
            ))
        } else {
            None
        };
        let gui = if wanted(GUI) {
            let bin = var("IWILLDO_E2E_GUI").ok_or("IWILLDO_E2E_GUI is not set")?;
            let vnc = var("IWILLDO_E2E_VNC")
                .ok_or("IWILLDO_E2E_VNC is not set")?
                .parse()
                .map_err(|e| format!("IWILLDO_E2E_VNC: {e}"))?;
            Some((PathBuf::from(bin), vnc))
        } else {
            None
        };
        let android = if wanted(ANDROID) {
            let adb = var("IWILLDO_E2E_ADB").ok_or("IWILLDO_E2E_ADB is not set")?;
            let serial = var("IWILLDO_E2E_SERIAL").ok_or("IWILLDO_E2E_SERIAL is not set")?;
            Some((PathBuf::from(adb), serial))
        } else {
            None
        };
        let bound = Duration::from_millis(
            var("IWILLDO_E2E_BOUND_MS")
                .map_or(Ok(3000), |v| v.parse())
                .map_err(|e| format!("IWILLDO_E2E_BOUND_MS: {e}"))?,
        );
        Ok(Config {
            out,
            tui,
            gui,
            android,
            bound,
            only,
        })
    }
}

/// The named checks and how they went.
#[derive(Default)]
struct Report {
    checks: Vec<(String, Result<String, String>)>,
}

impl Report {
    fn check(&mut self, name: &str, result: Result<String, String>) -> bool {
        match &result {
            Ok(detail) => println!("::: PASS {name}: {detail}"),
            Err(problem) => println!("::: FAIL {name}: {problem}"),
        }
        let ok = result.is_ok();
        self.checks.push((name.to_owned(), result));
        ok
    }

    fn failed(&self) -> usize {
        self.checks.iter().filter(|(_, r)| r.is_err()).count()
    }
}

/// Waits until `done` is `Ok`, up to `limit`; the last answer.
fn wait<T>(limit: Duration, mut done: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let deadline = Instant::now() + limit;
    loop {
        match done() {
            Ok(v) => return Ok(v),
            Err(e) if Instant::now() > deadline => return Err(e),
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// When each observer first showed each title (host time).
#[derive(Default)]
struct Seen {
    server: BTreeMap<String, Instant>,
    by: BTreeMap<(String, String), Instant>,
}

fn titles_of(data: &SpaceData) -> BTreeSet<String> {
    data.tasks
        .values()
        .filter(|t| t.trashed_at.is_none())
        .map(|t| t.title.clone())
        .collect()
}

fn main() -> ExitCode {
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("iwilldo-e2e: {e}");
            return ExitCode::from(2);
        }
    };
    match run(&config) {
        Ok(report) if report.failed() == 0 => {
            println!(
                "::: multi-device e2e: {}/{} checks passed",
                report.checks.len(),
                report.checks.len()
            );
            ExitCode::SUCCESS
        }
        Ok(report) => {
            println!(
                "::: multi-device e2e: {}/{} checks passed, {} failed",
                report.checks.len() - report.failed(),
                report.checks.len(),
                report.failed()
            );
            ExitCode::FAILURE
        }
        Err(e) => {
            println!("::: FAIL multi-device e2e: {e}");
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::too_many_lines)]
fn run(config: &Config) -> Result<Report, String> {
    let started = Instant::now();
    std::fs::create_dir_all(&config.out).map_err(|e| e.to_string())?;
    let mut report = Report::default();
    let today = {
        use chrono::Datelike;
        let d = chrono::Local::now().date_naive();
        LocalDate::from_ymd(d.year(), d.month(), d.day()).ok_or("today out of range")?
    };
    let days = Days { today };
    let mut parts: Vec<&str> = vec![LAPTOP, BOB];
    if config.tui.is_some() {
        parts.push(TUI);
    }
    if config.gui.is_some() {
        parts.push(GUI);
    }
    if config.android.is_some() {
        parts.push(ANDROID);
    }
    println!(
        "::: participants: {} (today {today}{})",
        parts.join(", "),
        config
            .only
            .as_ref()
            .map_or(String::new(), |o| format!(", only {o:?}"))
    );

    // ── the server, the testkit devices, the space ──
    let env = TestEnv::start();
    let laptop = env.device("alice", "laptop");
    let space: SpaceId = laptop.space_id().parse().map_err(|_| "no space id")?;
    let bob = env.device("bob", "bob");
    laptop.invite("bob");
    bob.wait_until("a member of alice's space", |vm| {
        vm.space.as_ref().is_some_and(|s| {
            s.id == space.to_string() || s.others.iter().any(|o| o.id == space.to_string())
        })
    });
    bob.switch_space(&space.to_string());

    // ── the real binaries, enrolled as alice ──
    let tui_net = env.network("127.0.0.1:0");
    let gui_net = env.network("127.0.0.1:0");
    let mut tui = match &config.tui {
        Some(bin) => {
            let dir = config.out.join("tui");
            let replica = dir.join("replica.db");
            env.enrol("alice", &replica, &tui_net);
            Some(Tui::start(bin, &dir, &replica)?)
        }
        None => None,
    };
    let mut gui = match &config.gui {
        Some((bin, vnc)) => {
            let dir = config.out.join("gui");
            let replica = dir.join("replica.db");
            env.enrol("alice", &replica, &gui_net);
            Some(Gui::start(bin, &dir, &replica, *vnc)?)
        }
        None => None,
    };

    // ── the phone ──
    let android_net = env.network("127.0.0.1:0");
    let issuer = env.issuer_url().to_owned();
    let issuer_port: u16 = issuer
        .trim_start_matches("http://")
        .split(['/', ':'])
        .nth(1)
        .and_then(|p| p.parse().ok())
        .ok_or("the issuer's port")?;
    let mut phone = match &config.android {
        Some((adb, serial)) => {
            let server = android_net.url();
            let today_s = today.to_string();
            let tz = std::env::var("TZ").ok();
            Some(Android::start(
                adb,
                serial,
                &[android_net.addr.port(), issuer_port],
                tz.as_deref(),
                &[
                    ("multiDevice", "1"),
                    ("syncServer", &server),
                    ("devOidcIssuer", &issuer),
                    ("today", &today_s),
                ],
            )?)
        }
        None => None,
    };

    // ── the watcher: when the server and each observer first show a title ──
    let seen = Arc::new(Mutex::new(Seen::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let expected = phase1_titles(&parts);
    let tui_reader = tui.as_ref().map(|t| {
        let reader = t.pty.reader();
        let others: Vec<String> = expected
            .iter()
            .filter(|(who, _)| *who != TUI)
            .map(|(_, t)| t.clone())
            .collect();
        reader.watch(&others);
        reader
    });
    let gui_ready = gui.as_ref().map(|g| g.ready.clone());

    let outcome = thread::scope(|scope| -> Result<(), String> {
        {
            let seen = Arc::clone(&seen);
            let stop = Arc::clone(&stop);
            let (env, laptop, bob) = (&env, &laptop, &bob);
            let gui_ready = gui_ready.clone();
            scope.spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let now = Instant::now();
                    let on_server = titles_of(&env.server_replica(space).materialize());
                    let laptop_sees = laptop.all_titles();
                    let bob_sees = bob.all_titles();
                    let gui_layout = gui_ready
                        .as_ref()
                        .map(|p| std::fs::read_to_string(p).unwrap_or_default());
                    let mut s = seen.lock().expect("seen");
                    for t in on_server {
                        s.server.entry(t).or_insert(now);
                    }
                    for t in laptop_sees {
                        s.by.entry((LAPTOP.into(), t)).or_insert(now);
                    }
                    for t in bob_sees {
                        s.by.entry((BOB.into(), t)).or_insert(now);
                    }
                    if let Some(layout) = gui_layout {
                        for line in layout.lines() {
                            if let Some(rest) = line.strip_prefix("row plan ") {
                                let title: Vec<&str> = rest.rsplitn(5, ' ').collect();
                                if let Some(t) = title.last() {
                                    s.by.entry((GUI.into(), (*t).to_owned())).or_insert(now);
                                }
                            }
                        }
                    }
                    drop(s);
                    thread::sleep(Duration::from_millis(20));
                }
            });
        }
        let result = choreography(
            config,
            &env,
            days,
            space,
            &parts,
            &expected,
            &laptop,
            &bob,
            tui.as_mut(),
            gui.as_mut(),
            phone.as_mut(),
            &seen,
            &mut report,
        );
        stop.store(true, Ordering::SeqCst);
        result
    });

    // ── live updates: the latency of every observer for others' tasks ──
    let s = seen.lock().expect("seen");
    let mut worst: BTreeMap<&str, Duration> = BTreeMap::new();
    let mut missing = Vec::new();
    let mut late = Vec::new();
    let android_clock = phone.as_ref().and_then(|p| p.report("clock"));
    for &observer in &parts {
        for (creator, title) in &expected {
            if *creator == observer {
                continue;
            }
            let Some(at_server) = s.server.get(title) else {
                missing.push(format!("{title} never reached the server"));
                continue;
            };
            let at = match observer {
                TUI => tui_reader.as_ref().and_then(|r| r.seen_at(title)),
                ANDROID => phone.as_ref().and_then(|p| {
                    let clock = android_clock.as_ref()?;
                    let base: i64 = clock.get("clock")?.parse().ok()?;
                    let report = p.reports().into_iter().find(|r| {
                        r.get("seen")
                            .is_some_and(|v| v.rsplit_once('@').is_some_and(|(t, _)| t == title))
                    })?;
                    let ms: i64 = report.get("seen")?.rsplit_once('@')?.1.parse().ok()?;
                    let delta = u64::try_from(ms - base).ok()?;
                    Some(clock.at + Duration::from_millis(delta))
                }),
                other => s.by.get(&(other.to_owned(), title.clone())).copied(),
            };
            match at {
                None => missing.push(format!("{observer} never showed {title:?}")),
                Some(at) => {
                    let took = at.saturating_duration_since(*at_server);
                    let w = worst.entry(observer).or_default();
                    *w = (*w).max(took);
                    if took > config.bound {
                        late.push(format!("{observer} showed {title:?} after {took:?}"));
                    }
                }
            }
        }
    }
    drop(s);
    let per: Vec<String> = worst
        .iter()
        .map(|(o, d)| format!("{o} {} ms", d.as_millis()))
        .collect();
    report.check(
        "live updates reach every participant",
        if missing.is_empty() {
            Ok(format!("{} participants × others' tasks", parts.len()))
        } else {
            Err(missing.join("; "))
        },
    );
    report.check(
        &format!("live updates within {} ms", config.bound.as_millis()),
        if late.is_empty() {
            Ok(format!("worst per observer: {}", per.join(", ")))
        } else {
            Err(format!("{}; worst: {}", late.join("; "), per.join(", ")))
        },
    );

    // ── request counts (no retry storm) ──
    let nets: Vec<(&str, &Proxy)> = vec![
        (LAPTOP, laptop.network()),
        (BOB, bob.network()),
        (TUI, &tui_net),
        (GUI, &gui_net),
        (ANDROID, &android_net),
    ];
    let counts: Vec<String> = nets
        .iter()
        .filter(|(w, _)| parts.contains(w))
        .map(|(w, n)| {
            format!(
                "{w} {} syncs/{} streams",
                n.stats().syncs(),
                n.stats().streams()
            )
        })
        .collect();
    let storms: Vec<String> = nets
        .iter()
        .filter(|(_, n)| n.stats().syncs() > 150 || n.stats().streams() > 60)
        .map(|(w, n)| format!("{w}: {:?}", n.stats().requests()))
        .collect();
    report.check(
        "no retry storm (≤ 150 syncs, ≤ 60 streams per participant)",
        if storms.is_empty() {
            Ok(counts.join(", "))
        } else {
            Err(storms.join("; "))
        },
    );

    if let Err(e) = outcome {
        report.check("the scenario ran to the end", Err(e));
    }
    if let Some(tui) = &tui {
        let _ = std::fs::write(config.out.join("tui/pty.log"), tui.pty.dump());
    }
    println!(
        "::: took {:.1} s; logs in {}",
        started.elapsed().as_secs_f64(),
        config.out.display()
    );
    Ok(report)
}

/// The phases, in order; each check goes to `report`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn choreography(
    config: &Config,
    env: &TestEnv,
    days: Days,
    space: SpaceId,
    parts: &[&str],
    expected: &[(&'static str, String)],
    laptop: &Device,
    bob: &Device,
    mut tui: Option<&mut Tui>,
    mut gui: Option<&mut Gui>,
    mut phone: Option<&mut Android>,
    seen: &Arc<Mutex<Seen>>,
    report: &mut Report,
) -> Result<(), String> {
    let today = days.today.to_string();
    // ── the phone joins (the others joined before it was started) ──
    // Until it has, no update can reach it live: a task created earlier
    // would time its launch and sign-in, not a live update.
    if let Some(phone) = phone.as_deref_mut() {
        let signed_in = wait(Duration::from_secs(120), || {
            if phone.report("signedIn").is_some() {
                Ok(true)
            } else if phone.running() {
                Err("no sign-in reported".to_owned())
            } else {
                Ok(false)
            }
        })
        .and_then(|joined| {
            if joined {
                Ok("before anyone creates a task".to_owned())
            } else {
                Err("the test ended first".to_owned())
            }
        });
        if !report.check("the phone signs in", signed_in) {
            return Err("the phone never joined".into());
        }
    }
    // ── phase 1: everyone creates ──
    for t in plan::tasks_of(LAPTOP) {
        laptop.capture(&format!("{t} @{today}"));
    }
    laptop.capture(&format!("{TEMPLATE} @{today}"));
    laptop.make_template(TEMPLATE, daily(1));
    laptop.sync();
    for t in plan::tasks_of(BOB) {
        bob.capture(&format!("{t} @{today}"));
    }
    bob.sync();
    if let Some(tui) = tui.as_deref_mut() {
        for t in plan::tasks_of(TUI) {
            tui.capture(&format!("{t} @{today}"))?;
        }
    }
    if let Some(gui) = gui.as_deref_mut() {
        for t in plan::tasks_of(GUI) {
            gui.capture(&format!("{t} @{today}"))?;
        }
    }
    let all: BTreeSet<String> = expected.iter().map(|(_, t)| t.clone()).collect();
    let on_server = wait(Duration::from_secs(240), || {
        let have = titles_of(&env.server_replica(space).materialize());
        let lacking: Vec<&String> = all.difference(&have).collect();
        if lacking.is_empty() {
            Ok(())
        } else {
            if let Some(p) = phone.as_deref_mut()
                && !p.running()
            {
                return Ok(());
            }
            Err(format!("the server lacks {lacking:?}"))
        }
    });
    if !report.check(
        "phase 1: every participant's tasks reach the server",
        on_server.map(|()| format!("{} tasks", all.len())),
    ) {
        return Err("phase 1 didn't complete".into());
    }
    // Everyone shows the others' tasks (the watcher records when).
    let shown = wait(Duration::from_secs(60), || {
        let s = seen.lock().expect("seen");
        let mut lacking = Vec::new();
        for &observer in parts {
            if matches!(observer, TUI | ANDROID) {
                continue;
            }
            for (creator, title) in expected {
                if *creator != observer && !s.by.contains_key(&(observer.to_owned(), title.clone()))
                {
                    lacking.push(format!("{observer}: {title}"));
                }
            }
        }
        if lacking.is_empty() {
            Ok(())
        } else {
            Err(lacking.join(", "))
        }
    });
    if let Err(e) = shown {
        report.check(
            "phase 1: every host participant shows the others' tasks",
            Err(e),
        );
    }

    // ── phase 2: edits on others' tasks ──
    let date = |n: i32| days.d(n).to_string();
    for edit in edits(LAPTOP, parts) {
        apply(laptop, &edit, days);
    }
    laptop.sync();
    for edit in edits(BOB, parts) {
        apply(bob, &edit, days);
    }
    bob.sync();
    if let Some(tui) = tui.as_deref_mut() {
        for edit in edits(TUI, parts) {
            match edit {
                Edit::Toggle(t) => tui.toggle(word(t)),
                Edit::Trash(t) => tui.trash(word(t)),
                Edit::Move(t, 1) => tui.tomorrow(word(t)),
                other => unreachable!("not a TUI edit: {other:?}"),
            }
        }
    }
    if let Some(gui) = gui.as_deref_mut() {
        for edit in edits(GUI, parts) {
            match edit {
                Edit::Toggle(t) => gui.toggle(t)?,
                Edit::Move(t, n) => gui.drag_to_day(t, &date(n))?,
                other => unreachable!("not a GUI edit: {other:?}"),
            }
        }
    }
    let server_final = wait(Duration::from_secs(240), || {
        let data = env.server_replica(space).materialize();
        final_of(&data, days, false, parts)
    });
    report.check(
        "phase 2: the server holds everyone's edits",
        server_final.clone().map(|()| "final state".into()),
    );

    // ── phase 3: every host participant converges, then the marker ──
    let host_converged = |marker: bool| {
        wait(Duration::from_secs(90), || {
            laptop.sync();
            bob.sync();
            let mut problems = Vec::new();
            for (who, d) in [(LAPTOP, laptop), (BOB, bob)] {
                if let Some(p) = env.snapshot_divergence(who, &d.snapshot()) {
                    problems.push(p);
                }
            }
            if let Some(t) = &tui
                && let Some(p) = env.replica_divergence(TUI, &t.replica)
            {
                problems.push(p);
            }
            if let Some(g) = &gui
                && let Some(p) = env.replica_divergence(GUI, &g.replica)
            {
                problems.push(p);
            }
            let data = env.server_replica(space).materialize();
            if let Err(e) = final_of(&data, days, marker, parts) {
                problems.push(format!("server: {e}"));
            }
            if problems.is_empty() {
                Ok(())
            } else {
                Err(problems.join("; "))
            }
        })
    };
    if let Err(e) = host_converged(false) {
        report.check("host replicas reach the final state", Err(e));
    }
    laptop.capture(&format!("{MARKER} @{today}"));
    laptop.sync();
    let converged = host_converged(true);
    let mut replicas: Vec<(&str, Option<PathBuf>)> = vec![(LAPTOP, None), (BOB, None)];
    if let Some(t) = &tui {
        replicas.push((TUI, Some(t.replica.clone())));
    }
    if let Some(g) = &gui {
        replicas.push((GUI, Some(g.replica.clone())));
    }
    report.check(
        "host replicas equal the server (registers, nothing to send) in the final state",
        converged.map(|()| {
            replicas
                .iter()
                .map(|(w, _)| *w)
                .collect::<Vec<_>>()
                .join(", ")
        }),
    );
    for (who, path) in &replicas {
        let data = match path {
            Some(p) => iwilldo_store::DeviceStore::open(p)
                .and_then(|s| s.load())
                .map_err(|e| e.to_string())?
                .spaces
                .get(&space)
                .map(|s| s.replica.materialize()),
            None => {
                let d = if *who == LAPTOP { laptop } else { bob };
                d.snapshot()
                    .spaces
                    .get(&space)
                    .map(|s| s.replica.materialize())
            }
        };
        let result = data
            .ok_or_else(|| "doesn't hold the space".to_owned())
            .and_then(|d| final_of(&d, days, true, parts))
            .map(|()| "final state".to_owned());
        report.check(&format!("{who}: the final state"), result);
    }

    // ── the phone: it saw the marker, synced, and left its replica ──
    if let Some(phone) = phone {
        let finished = phone.finish(Duration::from_secs(300));
        report.check("am instrument: MultiDeviceE2eTest", finished);
        let copy = config.out.join("android-replica.db");
        let pulled = phone.pull_replica(&copy);
        let compared = pulled.and_then(|()| match env.replica_divergence(ANDROID, &copy) {
            None => Ok(()),
            Some(p) => Err(p),
        });
        let data = compared.and_then(|()| {
            iwilldo_store::DeviceStore::open(&copy)
                .and_then(|s| s.load())
                .map_err(|e| e.to_string())
                .and_then(|s| {
                    s.spaces
                        .get(&space)
                        .map(|s| s.replica.materialize())
                        .ok_or_else(|| "doesn't hold the space".to_owned())
                })
        });
        report.check(
            "android: its replica equals the server in the final state",
            data.and_then(|d| final_of(&d, days, true, parts))
                .map(|()| "registers equal, final state".to_owned()),
        );
    }
    Ok(())
}

/// The final state of the participants that ran.
fn final_of(data: &SpaceData, days: Days, marker: bool, parts: &[&str]) -> Result<(), String> {
    plan::check_final(data, days, marker, parts)
}

/// A word of a title that only it has (search finds it alone).
fn word(title: &str) -> &str {
    title.rsplit(' ').next().unwrap_or(title)
}

fn apply(device: &Device, edit: &Edit, days: Days) {
    match edit {
        Edit::Toggle(t) => device.toggle_done(t),
        Edit::Trash(t) => device.trash(t),
        Edit::Restore(t) => device.restore(t),
        Edit::Move(t, n) => device.move_to_day(t, &days.d(*n).to_string()),
    }
}

/// `who`'s edits on the tasks of participants that run.
fn edits(who: &str, parts: &[&str]) -> Vec<Edit> {
    plan::edits_of(who)
        .into_iter()
        .filter(|e| parts.contains(&plan::owner(e.target())))
        .collect()
}
