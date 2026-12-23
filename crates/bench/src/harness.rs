//! A plain timing harness (no criterion: medians of a few runs are enough
//! for budgets in milliseconds, and the dependency tree stays as it is).
//!
//! Each row gives wall-clock time and the process's CPU time. On a machine
//! that is busy with other work, wall time includes waiting for a core; CPU
//! time doesn't, so it is the number to compare between two such runs.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// Milliseconds of CPU this process has used, where the platform says
/// (`--no-cpu`: never; valgrind can't run rustix's clock).
pub fn cpu_ms() -> Option<f64> {
    static OFF: LazyLock<bool> = LazyLock::new(|| std::env::args().any(|a| a == "--no-cpu"));
    if *OFF {
        return None;
    }
    #[cfg(unix)]
    {
        let t = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
        Some(t.tv_sec as f64 * 1e3 + t.tv_nsec as f64 / 1e6)
    }
    #[cfg(not(unix))]
    None
}

/// The one-minute load average ("?" where there is none).
pub fn load() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| s.split(' ').next().map(str::to_owned))
        .unwrap_or_else(|| "?".to_owned())
}

/// Accumulates what one run times, leaving its preparation out.
#[derive(Default)]
pub struct Clock {
    wall: Duration,
    cpu: Option<f64>,
}

impl Clock {
    /// Runs and times `work`; several calls in one run add up.
    pub fn time<T>(&mut self, work: impl FnOnce() -> T) -> T {
        let (cpu, start) = (cpu_ms(), Instant::now());
        let out = work();
        self.wall += start.elapsed();
        if let (Some(before), Some(after)) = (cpu, cpu_ms()) {
            *self.cpu.get_or_insert(0.0) += after - before;
        }
        out
    }
}

pub struct Bench {
    filter: Option<String>,
    runs: Option<usize>,
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    }
}

impl Bench {
    /// Reads the filter (`cargo bench … -- toggle`) and `--runs=N` (instead
    /// of each row's own number) from the arguments, and prints the table's
    /// head.
    pub fn from_args() -> Bench {
        let filter = std::env::args().skip(1).find(|a| !a.starts_with('-'));
        let runs = std::env::args().find_map(|a| a.strip_prefix("--runs=")?.parse().ok());
        println!("| Scenario | Budget (ms) | Median | Min–max | CPU median | Runs | Load |");
        println!("|---|---:|---:|---:|---:|---:|---:|");
        Bench { filter, runs }
    }

    pub fn wants(&self, name: &str) -> bool {
        self.filter.as_ref().is_none_or(|f| name.contains(f))
    }

    /// `runs` timed runs of `run` (given its number) after one warm-up.
    pub fn row(
        &self,
        name: &str,
        budget_ms: Option<f64>,
        runs: usize,
        mut run: impl FnMut(usize, &mut Clock),
    ) {
        if !self.wants(name) {
            return;
        }
        let runs = self.runs.unwrap_or(runs).max(1);
        run(0, &mut Clock::default());
        let (mut wall, mut cpu) = (Vec::new(), Vec::new());
        for i in 1..=runs {
            let mut clock = Clock::default();
            run(i, &mut clock);
            wall.push(clock.wall.as_secs_f64() * 1e3);
            cpu.extend(clock.cpu);
        }
        wall.sort_by(f64::total_cmp);
        cpu.sort_by(f64::total_cmp);
        println!(
            "| {name} | {} | {:.2} | {:.2}–{:.2} | {} | {runs} | {} |",
            budget_ms.map_or(String::new(), |b| b.to_string()),
            median(&wall),
            wall[0],
            wall[wall.len() - 1],
            if cpu.is_empty() {
                "?".to_owned()
            } else {
                format!("{:.2}", median(&cpu))
            },
            load(),
        );
    }
}
