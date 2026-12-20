//! `wbd-inspect <dump-dir> [--json]`: opens a fork storage dump with the
//! HyperDB reader and prints, per file and table, the rows SQLite holds and
//! the rows the reader decoded (typed or raw). Exits 1 if anything fails to
//! decode or a count disagrees. Used by the T4 stub on fresh dumps.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use iwilldo_migrate::WbdDump;
use iwilldo_migrate::dump::{MAIN_TYPED, SPACE_TYPED, USER_TYPED};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut dir = None;
    let mut json = false;
    for arg in args.by_ref() {
        match arg.as_str() {
            "--json" => json = true,
            "-h" | "--help" => {
                println!("usage: wbd-inspect <dump-dir> [--json]");
                return ExitCode::SUCCESS;
            }
            _ if dir.is_none() => dir = Some(PathBuf::from(arg)),
            _ => {
                eprintln!("wbd-inspect: unexpected argument {arg}");
                return ExitCode::from(2);
            }
        }
    }
    let Some(dir) = dir else {
        eprintln!("usage: wbd-inspect <dump-dir> [--json]");
        return ExitCode::from(2);
    };

    let dump = match WbdDump::open(&dir) {
        Ok(dump) => dump,
        Err(error) => {
            eprintln!("wbd-inspect: {error}");
            return ExitCode::FAILURE;
        }
    };
    let counts = dump.table_counts();
    let read = dump.rows_read();
    let mismatches = mismatches(&counts, &read);

    if json {
        let doc =
            serde_json::json!({ "tables": counts, "rows_read": read, "mismatches": mismatches });
        println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
    } else {
        print_report(&dump, &counts, &read);
    }
    for problem in &mismatches {
        eprintln!("wbd-inspect: {problem}");
    }
    if mismatches.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

type Counts = BTreeMap<String, BTreeMap<String, u64>>;

/// Every row table must have been read in full.
fn mismatches(counts: &Counts, read: &Counts) -> Vec<String> {
    let mut out = Vec::new();
    for (file, tables) in read {
        for (table, n) in tables {
            let stored = counts.get(file).and_then(|t| t.get(table)).copied();
            if stored != Some(*n) {
                out.push(format!("{file} {table}: read {n}, stored {stored:?}"));
            }
        }
    }
    out
}

fn print_report(dump: &WbdDump, counts: &Counts, read: &Counts) {
    let total: u64 = read.values().flat_map(|t| t.values()).sum();
    let typed: u64 = read
        .iter()
        .flat_map(|(file, tables)| {
            let kind = typed_tables(file);
            tables
                .iter()
                .filter(move |(table, _)| kind.contains(&table.as_str()))
                .map(|(_, n)| *n)
        })
        .sum();
    println!(
        "wbd-inspect: {}: {} files ({} user, {} space), {total} rows read ({typed} typed, {} raw), {} attachment files",
        dump.root.display(),
        counts.len(),
        dump.users.len(),
        dump.spaces.len(),
        total - typed,
        dump.attachment_files.len(),
    );
    for (file, tables) in counts {
        println!("  {file}");
        let kind = typed_tables(file);
        for (table, stored) in tables {
            let how = match read.get(file).and_then(|t| t.get(table)) {
                Some(n) if kind.contains(&table.as_str()) => format!("{n} typed"),
                Some(n) => format!("{n} raw"),
                None => "not a row table".to_owned(),
            };
            if *stored > 0 || kind.contains(&table.as_str()) {
                println!("    {table:<32} {stored:>5}  {how}");
            }
        }
    }
}

fn typed_tables(file: &str) -> &'static [&'static str] {
    if file == "main-main.sqlite" {
        MAIN_TYPED
    } else if file.starts_with("user-") {
        USER_TYPED
    } else if file.starts_with("space-") {
        SPACE_TYPED
    } else {
        &[]
    }
}
