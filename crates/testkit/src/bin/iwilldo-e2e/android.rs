//! The phone: the real app on an emulator, running `MultiDeviceE2eTest`
//! through `am instrument` (raw status output, read as it comes), with the
//! server's and the issuer's ports reversed into the emulator.

use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub const PACKAGE: &str = "com.idanreed.iwilldo";
pub const TEST_CLASS: &str = "com.idanreed.iwilldo.MultiDeviceE2eTest";
pub const RUNNER: &str = "com.idanreed.iwilldo.test/androidx.test.runner.AndroidJUnitRunner";
/// The test's own status reports (`seen`, `clock`, the phases).
const STATUS_CODE: i32 = 7;

/// One `INSTRUMENTATION_STATUS` block.
#[derive(Clone, Debug)]
pub struct Status {
    pub code: i32,
    pub values: Vec<(String, String)>,
    /// When the host read it.
    pub at: Instant,
}

impl Status {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Default)]
struct Parsed {
    statuses: Vec<Status>,
    result: String,
    lines: Vec<String>,
}

pub struct Android {
    adb: PathBuf,
    pub serial: String,
    child: Child,
    reader: Option<JoinHandle<()>>,
    parsed: Arc<Mutex<Parsed>>,
}

pub fn adb(adb: &Path, serial: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(adb)
        .arg("-s")
        .arg(serial)
        .args(args)
        .output()
        .map_err(|e| format!("adb {args:?}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "adb {args:?}: {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

impl Android {
    /// Reverses `ports` into the emulator, sets its zone to `tz` (the
    /// host's, so "today" agrees), and starts the test.
    pub fn start(
        adb_path: &Path,
        serial: &str,
        ports: &[u16],
        tz: Option<&str>,
        args: &[(&str, &str)],
    ) -> Result<Android, String> {
        for port in ports {
            let spec = format!("tcp:{port}");
            adb(adb_path, serial, &["reverse", &spec, &spec])?;
        }
        if let Some(tz) = tz {
            adb(
                adb_path,
                serial,
                &["shell", "cmd", "alarm", "set-timezone", tz],
            )?;
        }
        let mut cmd = Command::new(adb_path);
        cmd.arg("-s").arg(serial).args([
            "shell",
            "am",
            "instrument",
            "-w",
            "-r",
            "-e",
            "class",
            TEST_CLASS,
        ]);
        for (k, v) in args {
            cmd.args(["-e", k, v]);
        }
        cmd.arg(RUNNER)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("am instrument: {e}"))?;
        let stdout = child.stdout.take().expect("piped");
        let parsed = Arc::new(Mutex::new(Parsed::default()));
        let sink = Arc::clone(&parsed);
        let reader = thread::spawn(move || {
            let mut values: Vec<(String, String)> = Vec::new();
            let mut in_result = false;
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let line = line.trim_end_matches('\r').to_owned();
                let mut p = sink.lock().expect("parsed");
                p.lines.push(line.clone());
                if let Some(kv) = line.strip_prefix("INSTRUMENTATION_STATUS: ") {
                    in_result = false;
                    let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                    values.push((k.to_owned(), v.to_owned()));
                } else if let Some(code) = line.strip_prefix("INSTRUMENTATION_STATUS_CODE: ") {
                    in_result = false;
                    p.statuses.push(Status {
                        code: code.trim().parse().unwrap_or(i32::MIN),
                        values: std::mem::take(&mut values),
                        at: Instant::now(),
                    });
                } else if let Some(r) = line.strip_prefix("INSTRUMENTATION_RESULT: ") {
                    in_result = true;
                    p.result.push_str(r);
                    p.result.push('\n');
                } else if line.starts_with("INSTRUMENTATION_CODE: ") {
                    in_result = false;
                } else if in_result {
                    p.result.push_str(&line);
                    p.result.push('\n');
                } else if let Some((_, v)) = values.last_mut() {
                    // A value over several lines (a stack trace).
                    v.push('\n');
                    v.push_str(&line);
                }
            }
        });
        Ok(Android {
            adb: adb_path.to_path_buf(),
            serial: serial.to_owned(),
            child,
            reader: Some(reader),
            parsed,
        })
    }

    /// The test's own reports so far (`seen`, `clock`, …).
    pub fn reports(&self) -> Vec<Status> {
        self.parsed
            .lock()
            .expect("parsed")
            .statuses
            .iter()
            .filter(|s| s.code == STATUS_CODE)
            .cloned()
            .collect()
    }

    /// The last report with `key`, if any.
    pub fn report(&self, key: &str) -> Option<Status> {
        self.reports()
            .into_iter()
            .rev()
            .find(|s| s.get(key).is_some())
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Waits for the run to end (killing it after `limit`), then checks
    /// that exactly one test ran and passed: no failure, error, ignored
    /// test or failed assumption (an assumption failure is how the class
    /// skips itself without its arguments). Returns the summary line.
    pub fn finish(&mut self, limit: Duration) -> Result<String, String> {
        let deadline = Instant::now() + limit;
        while self.running() {
            if Instant::now() > deadline {
                let _ = self.child.kill();
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let p = self.parsed.lock().expect("parsed");
        let ours = |s: &&Status| s.get("class") == Some(TEST_CLASS);
        let started = p
            .statuses
            .iter()
            .filter(ours)
            .filter(|s| s.code == 1)
            .count();
        let passed = p
            .statuses
            .iter()
            .filter(ours)
            .filter(|s| s.code == 0)
            .count();
        let bad: Vec<String> = p
            .statuses
            .iter()
            .filter(|s| s.get("class").is_some() && !matches!(s.code, 0 | 1))
            .map(|s| {
                format!(
                    "code {} {}: {}",
                    s.code,
                    s.get("test").unwrap_or("?"),
                    s.get("stack")
                        .unwrap_or("")
                        .lines()
                        .take(12)
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            })
            .collect();
        let summary = p
            .result
            .lines()
            .find(|l| {
                l.starts_with("OK (") || l.starts_with("FAILURES") || l.starts_with("Tests run")
            })
            .unwrap_or("")
            .to_owned();
        if started == 1 && passed == 1 && bad.is_empty() && summary == "OK (1 test)" {
            Ok(format!("{summary}: {TEST_CLASS} 1/1 passed (0 skipped)"))
        } else {
            Err(format!(
                "am instrument: {started} started, {passed} passed, problems {bad:?}, result {:?}\n{}",
                p.result,
                p.lines
                    .iter()
                    .rev()
                    .take(40)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            ))
        }
    }

    /// Copies the replica the test left (`files/e2e-replica.db`) to `to`.
    pub fn pull_replica(&self, to: &Path) -> Result<(), String> {
        let out = Command::new(&self.adb)
            .arg("-s")
            .arg(&self.serial)
            .args(["exec-out", "run-as", PACKAGE, "cat", "files/e2e-replica.db"])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() || out.stdout.len() < 512 {
            return Err(format!(
                "no replica copy on the phone ({} bytes): {}",
                out.stdout.len(),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        std::fs::write(to, &out.stdout).map_err(|e| e.to_string())
    }
}

impl Drop for Android {
    fn drop(&mut self) {
        if self.running() {
            let _ = self.child.kill();
        }
    }
}
