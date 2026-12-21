//! Importer goldens (PLAN.md §6 T1): every `fixtures/wbd/<case>/` dump, made
//! by the pinned fork itself, is imported with fixed options and compared
//! with `fixtures/wbd/<case>/import/`:
//! - `import.json`: the normalised `ImportData` (`golden::import_json`);
//! - `archive/`: the legacy archive, file by file (it holds `report.json`).
//!
//! `UPDATE_GOLDENS=1 cargo nextest run -p iwilldo-migrate` rewrites them;
//! review the diff before committing (`docs/migration.md` §Goldens).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use iwilldo_migrate::golden::import_json;
use iwilldo_migrate::import::DEFAULT_IMPORT_NODE;
use iwilldo_migrate::{ImportOptions, Migration, WbdDump, migrate};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/wbd")
}

/// Every case directory (one holding `db/`).
fn cases() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(fixtures())
        .expect("fixtures/wbd")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.join("db").is_dir())
        .collect();
    out.sort();
    out
}

/// The import time of a case: 09:00 UTC the day after it was recorded, so
/// the recurring window covers the fixture's dates.
fn options(case: &Path) -> ImportOptions {
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(case.join("dump.json")).expect("dump.json"))
            .expect("dump.json parses");
    let day = manifest["dumped_at_today"]
        .as_str()
        .expect("dumped_at_today");
    let midnight: iwilldo_domain::LocalDate = day.parse().expect("a date");
    ImportOptions {
        now_ms: midnight.utc_midnight_ms() + 33 * 3_600_000,
        node: DEFAULT_IMPORT_NODE,
        tz: chrono_tz::UTC,
    }
}

pub fn import(case: &Path) -> (Migration, ImportOptions) {
    let dump = WbdDump::open(case).expect("the dump opens");
    let opts = options(case);
    let migration = migrate(&dump, &opts).unwrap_or_else(|e| panic!("{}: {e}", case.display()));
    (migration, opts)
}

fn walk(dir: &Path, base: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries {
        let path = e.expect("entry").path();
        if path.is_dir() {
            walk(&path, base, out);
        } else {
            let rel = path
                .strip_prefix(base)
                .expect("under base")
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, std::fs::read(&path).expect("readable"));
        }
    }
}

/// The first differing line of two texts, for a readable failure.
fn first_difference(expected: &[u8], actual: &[u8]) -> String {
    let (e, a) = (
        String::from_utf8_lossy(expected),
        String::from_utf8_lossy(actual),
    );
    for (n, (el, al)) in e.lines().zip(a.lines()).enumerate() {
        if el != al {
            return format!("line {}:\n  expected: {el}\n  actual:   {al}", n + 1);
        }
    }
    format!(
        "{} lines expected, {} actual",
        e.lines().count(),
        a.lines().count()
    )
}

#[test]
fn every_case_matches_its_goldens() {
    let update = std::env::var_os("UPDATE_GOLDENS").is_some_and(|v| v == "1");
    let cases = cases();
    assert!(cases.len() >= 3, "fixtures/wbd has the M0 and M1 cases");
    let mut failures = Vec::new();
    for case in &cases {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let (migration, opts) = import(case);
        let json = serde_json::to_string_pretty(&import_json(&migration.data, opts.stamp()))
            .expect("JSON")
            + "\n";
        let golden = case.join("import");
        if update {
            let _ = std::fs::remove_dir_all(&golden);
            std::fs::create_dir_all(&golden).unwrap();
            std::fs::write(golden.join("import.json"), &json).unwrap();
            migration.archive.write_to(&golden.join("archive")).unwrap();
            continue;
        }

        match std::fs::read(golden.join("import.json")) {
            Ok(expected) if expected == json.as_bytes() => {}
            Ok(expected) => failures.push(format!(
                "{name}: import.json differs at {}",
                first_difference(&expected, json.as_bytes())
            )),
            Err(e) => failures.push(format!("{name}: import/import.json: {e}")),
        }

        let mut expected = BTreeMap::new();
        walk(
            &golden.join("archive"),
            &golden.join("archive"),
            &mut expected,
        );
        let actual: BTreeMap<String, Vec<u8>> = migration
            .archive
            .files
            .keys()
            .map(|p| (p.clone(), migration.archive.bytes(p).expect("archive file")))
            .collect();
        for path in expected.keys().filter(|p| !actual.contains_key(*p)) {
            failures.push(format!("{name}: archive/{path} is no longer written"));
        }
        for (path, bytes) in &actual {
            match expected.get(path) {
                None => failures.push(format!("{name}: archive/{path} is new")),
                Some(e) if e != bytes => failures.push(format!(
                    "{name}: archive/{path} differs at {}",
                    first_difference(e, bytes)
                )),
                Some(_) => {}
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} golden mismatches (UPDATE_GOLDENS=1 rewrites them; review the diff):\n{}",
        failures.len(),
        failures.join("\n")
    );
}
