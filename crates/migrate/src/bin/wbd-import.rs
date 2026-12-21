//! `wbd-import <dump-dir> [options]`: a dry run of `iwilldo-server
//! import-wbd`. Reads a fork storage dump, maps it to IWillDo and prints the
//! import report; optionally writes the normalised `ImportData` and the
//! legacy archive. Writes nothing to any IWillDo database.
//!
//! Options:
//!   --archive DIR   write the legacy archive to DIR (absent or empty)
//!   --json FILE     write the normalised ImportData (`-` for stdout)
//!   --report FILE   write the report as JSON
//!   --tz ZONE       the users' IANA time zone (default $IWILLDO_TZ, else UTC)
//!   --now TIME      the import time, Unix ms or RFC 3339 (default: now)
//!   --node HEX      the import stamp's node (default: 0069646f2d776264)

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use iwilldo_migrate::golden::import_json;
use iwilldo_migrate::import::{DEFAULT_IMPORT_NODE, parse_iso_ms};
use iwilldo_migrate::{ImportOptions, WbdDump, migrate};

const USAGE: &str = "usage: wbd-import <dump-dir> [--archive DIR] [--json FILE] [--report FILE] [--tz ZONE] [--now MS|RFC3339] [--node HEX]";

struct Args {
    dir: PathBuf,
    archive: Option<PathBuf>,
    json: Option<String>,
    report: Option<PathBuf>,
    tz: String,
    now: Option<String>,
    node: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let mut out = Args {
        dir: PathBuf::new(),
        archive: None,
        json: None,
        report: None,
        tz: std::env::var("IWILLDO_TZ").unwrap_or_else(|_| "UTC".into()),
        now: None,
        node: None,
    };
    let mut dir = None;
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Err(String::new()),
            "--archive" => out.archive = Some(value("--archive")?.into()),
            "--json" => out.json = Some(value("--json")?),
            "--report" => out.report = Some(value("--report")?.into()),
            "--tz" => out.tz = value("--tz")?,
            "--now" => out.now = Some(value("--now")?),
            "--node" => out.node = Some(value("--node")?),
            _ if dir.is_none() && !arg.starts_with('-') => dir = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument {arg}")),
        }
    }
    out.dir = dir.ok_or("a dump directory is required")?;
    Ok(out)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) if e.is_empty() => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("wbd-import: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let tz = match args.tz.parse::<chrono_tz::Tz>() {
        Ok(tz) => tz,
        Err(_) => {
            eprintln!("wbd-import: unknown time zone {:?}", args.tz);
            return ExitCode::from(2);
        }
    };
    let now_ms = match args.now.as_deref() {
        None => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0),
        Some(s) => match s.parse::<i64>().ok().or_else(|| parse_iso_ms(s)) {
            Some(ms) => ms,
            None => {
                eprintln!("wbd-import: --now {s:?} is neither Unix ms nor RFC 3339");
                return ExitCode::from(2);
            }
        },
    };
    let node = match args.node.as_deref() {
        None => DEFAULT_IMPORT_NODE,
        Some(h) => match u64::from_str_radix(h, 16) {
            Ok(n) if n != 0 => n,
            _ => {
                eprintln!("wbd-import: --node {h:?} is not a non-zero hex u64");
                return ExitCode::from(2);
            }
        },
    };

    let dump = match WbdDump::open(&args.dir) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("wbd-import: {e}");
            return ExitCode::FAILURE;
        }
    };
    let opts = ImportOptions { now_ms, node, tz };
    let migration = match migrate(&dump, &opts) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("wbd-import: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(path) = &args.json {
        let text = serde_json::to_string_pretty(&import_json(&migration.data, opts.stamp()))
            .expect("JSON")
            + "\n";
        let written = if path == "-" {
            print!("{text}");
            Ok(())
        } else {
            std::fs::write(path, text)
        };
        if let Err(e) = written {
            eprintln!("wbd-import: {path}: {e}");
            return ExitCode::FAILURE;
        }
    }
    if let Some(path) = &args.report
        && let Err(e) = std::fs::write(path, migration.report.to_json())
    {
        eprintln!("wbd-import: {}: {e}", path.display());
        return ExitCode::FAILURE;
    }
    if let Some(dir) = &args.archive {
        if let Err(e) = migration.archive.write_to(dir) {
            eprintln!("wbd-import: archive {}: {e}", dir.display());
            return ExitCode::FAILURE;
        }
        eprintln!(
            "wbd-import: wrote {} archive files to {}",
            migration.archive.files.len(),
            dir.display()
        );
    }
    if args.json.as_deref() != Some("-") {
        print!("{}", migration.report.to_markdown());
    }
    ExitCode::SUCCESS
}
