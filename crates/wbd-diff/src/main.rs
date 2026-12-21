//! `wbd-diff`: T4's runner (see the crate docs).
//!
//! ```text
//! wbd-diff --fork-state <old-ido state.json> [--cases N] [--seed S] [--jobs J]
//!          [--fixtures DIR] [--corpus K] [--budget B] [--max-failures F]
//! wbd-diff --replay DIR          IWillDo alone against stored cases
//! (--memory: the in-memory double instead of the real server)
//! wbd-diff --show SEED CASE      print a generated script
//! ```

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use iwilldo_wbd_diff::exec::{Ours, Server};
use iwilldo_wbd_diff::script::{FORMAT, Fixture};
use iwilldo_wbd_diff::{compare, generate, minimise, replay, run_case};
use tokio::sync::Mutex;

struct Args {
    cases: u64,
    seed: u64,
    jobs: usize,
    fork: Option<String>,
    fixtures: PathBuf,
    corpus: u64,
    budget: usize,
    max_failures: usize,
    replay: Option<PathBuf>,
    memory: bool,
    show: Option<(u64, u64)>,
}

fn usage(problem: &str) -> ! {
    eprintln!("wbd-diff: {problem}");
    eprintln!(
        "usage: wbd-diff --fork-state FILE | --fork URL [--cases N] [--seed S] [--jobs J] [--fixtures DIR] [--corpus K] [--budget B] [--max-failures F]\n       wbd-diff --replay DIR\n       wbd-diff --show SEED CASE"
    );
    std::process::exit(2);
}

fn parse() -> Args {
    let mut args = Args {
        cases: 100,
        seed: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_secs()),
        jobs: 4,
        fork: None,
        fixtures: PathBuf::from("fixtures/wbd-diff"),
        corpus: 0,
        budget: 120,
        max_failures: 5,
        replay: None,
        memory: false,
        show: None,
    };
    let mut it = std::env::args().skip(1);
    let number = |v: Option<String>, flag: &str| -> u64 {
        v.and_then(|v| v.parse().ok())
            .unwrap_or_else(|| usage(&format!("{flag} needs a number")))
    };
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--cases" => args.cases = number(it.next(), "--cases"),
            "--seed" => args.seed = number(it.next(), "--seed"),
            "--jobs" => args.jobs = number(it.next(), "--jobs").max(1) as usize,
            "--corpus" => args.corpus = number(it.next(), "--corpus"),
            "--budget" => args.budget = number(it.next(), "--budget") as usize,
            "--max-failures" => args.max_failures = number(it.next(), "--max-failures") as usize,
            "--fixtures" => {
                args.fixtures = it
                    .next()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| usage("--fixtures needs a dir"))
            }
            "--replay" => {
                args.replay = Some(
                    it.next()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| usage("--replay needs a dir")),
                )
            }
            "--fork" => args.fork = it.next(),
            "--memory" => args.memory = true,
            "--fork-state" => {
                let path = it
                    .next()
                    .unwrap_or_else(|| usage("--fork-state needs a file"));
                let text = std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| usage(&format!("{path}: {e}")));
                let state: serde_json::Value =
                    serde_json::from_str(&text).unwrap_or_else(|e| usage(&format!("{path}: {e}")));
                args.fork = state["base_url"].as_str().map(str::to_owned);
            }
            "--show" => {
                let seed = number(it.next(), "--show");
                let case = number(it.next(), "--show");
                args.show = Some((seed, case));
            }
            other => usage(&format!("unknown argument {other}")),
        }
    }
    args
}

#[tokio::main]
async fn main() {
    let args = parse();
    if let Some((seed, case)) = args.show {
        println!(
            "{}",
            serde_json::to_string_pretty(&generate::generate(seed, case)).unwrap()
        );
        return;
    }
    let ours = if args.memory {
        Ours::start_memory().await
    } else {
        Ours::start().await
    };
    if let Some(dir) = &args.replay {
        let mut failed = 0;
        let cases = iwilldo_wbd_diff::fixtures(dir);
        for (name, fixture) in &cases {
            if let Some(report) = replay(&ours, fixture).await {
                failed += 1;
                println!("--- {name} differs:\n{report}");
            }
        }
        println!(
            "::: wbd-diff replay: {} cases, {} differ ({})",
            cases.len(),
            failed,
            ours.kind()
        );
        ours.stop().await;
        std::process::exit(i32::from(failed > 0));
    }
    let Some(fork) = args.fork.clone() else {
        usage("pass --fork-state or --fork");
    };
    let fork = Server::new(&fork);
    let nonce = format!("{:x}{:x}", args.seed, std::process::id());
    println!(
        "wbd-diff: {} cases, seed {}, {} jobs, fork {}, IWillDo: {}",
        args.cases,
        args.seed,
        args.jobs,
        fork.base,
        ours.kind()
    );

    let next = Arc::new(AtomicU64::new(0));
    let steps = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicU64::new(0));
    let failures = Arc::new(Mutex::new(Vec::<(u64, usize)>::new()));
    let corpus = Arc::new(Mutex::new(Vec::<Fixture>::new()));
    let mut workers = Vec::new();
    for _ in 0..args.jobs {
        let (fork, ours, nonce) = (fork.clone(), ours.clone(), nonce.clone());
        let (next, steps, done, failures, corpus) = (
            next.clone(),
            steps.clone(),
            done.clone(),
            failures.clone(),
            corpus.clone(),
        );
        let (cases, seed, keep) = (args.cases, args.seed, args.corpus);
        workers.push(tokio::spawn(async move {
            loop {
                let case = next.fetch_add(1, Ordering::Relaxed);
                if case >= cases {
                    break;
                }
                let script = generate::generate(seed, case);
                let result = run_case(&fork, &ours, &nonce, &script).await;
                steps.fetch_add(script.steps.len(), Ordering::Relaxed);
                match result.first_diff() {
                    Some(step) => {
                        println!(
                            "case {case}: differs at step {}\n{}",
                            step + 1,
                            compare::report(&script, &result.fork, &result.ours, 3)
                        );
                        failures.lock().await.push((case, step));
                    }
                    None if case < keep => corpus.lock().await.push(Fixture {
                        format: FORMAT.to_owned(),
                        note: "regression corpus: identical on both servers when recorded"
                            .to_owned(),
                        script: script.clone(),
                        expected: result.fork,
                    }),
                    None => {}
                }
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                if n % 100 == 0 {
                    println!("wbd-diff: {n}/{cases} cases run");
                }
            }
        }));
    }
    for w in workers {
        w.await.expect("a worker");
    }

    std::fs::create_dir_all(&args.fixtures).expect("the fixtures directory");
    for fixture in corpus.lock().await.iter() {
        let path = args.fixtures.join(format!(
            "corpus-{}-{}.json",
            fixture.script.seed, fixture.script.case
        ));
        write(&path, fixture);
    }
    let mut failures = failures.lock().await.clone();
    failures.sort();
    for (case, step) in failures.iter().take(args.max_failures) {
        let script = generate::generate(args.seed, *case);
        println!(
            "wbd-diff: minimising case {case} ({} steps)",
            script.steps.len()
        );
        let small = minimise(&fork, &ours, &nonce, &script, args.budget).await;
        let result = run_case(&fork, &ours, &nonce, &small).await;
        let Some(at) = result.first_diff() else {
            println!("wbd-diff: case {case} no longer differs when rerun (flaky?)");
            continue;
        };
        let fixture = Fixture {
            format: FORMAT.to_owned(),
            note: format!(
                "seed {} case {case}: first differed at step {} of the full script; minimised to {} steps, differs at step {}",
                args.seed,
                step + 1,
                small.steps.len(),
                at + 1
            ),
            script: small.clone(),
            expected: result.fork.clone(),
        };
        let path = args
            .fixtures
            .join(format!("diff-{}-{case}.json", args.seed));
        write(&path, &fixture);
        println!(
            "wbd-diff: case {case} minimised to {} steps → {}\n{}",
            small.steps.len(),
            path.display(),
            compare::report(&small, &result.fork, &result.ours, 5)
        );
    }
    println!(
        "::: wbd-diff: {} cases ({} steps), {} differ; seed {}",
        args.cases,
        steps.load(Ordering::Relaxed),
        failures.len(),
        args.seed
    );
    println!(
        "::: wbd-diff: migration round trip (fork dump → import-wbd → MCP): PENDING (needs A-migrate's import and B2's import-wbd)"
    );
    ours.stop().await;
    std::process::exit(i32::from(!failures.is_empty()));
}

fn write(path: &std::path::Path, fixture: &Fixture) {
    let text = serde_json::to_string_pretty(fixture).expect("serialises") + "\n";
    std::fs::write(path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}
