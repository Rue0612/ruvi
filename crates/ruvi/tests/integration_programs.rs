//! Some crates have one program for all their integration tests, `tests/all.rs`
//! (decision 0152). Cargo doesn't look for the other files of those crates, so
//! a file that `all.rs` leaves out would never run, and nothing would say so.

use std::fs;
use std::path::Path;

const PROGRAM: &str = "all";

/// Names of the files right in `tests` that hold tests.
fn test_files(tests: &Path) -> Vec<String> {
    let files = fs::read_dir(tests)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    files
        .filter(|path| path.extension().is_some_and(|end| end == "rs"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .filter(|name| name != PROGRAM)
        .collect()
}

#[test]
fn every_integration_test_runs() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut checked = 0;
    let mut left_out = Vec::new();
    for entry in fs::read_dir(crates).unwrap() {
        let krate = entry.unwrap().path();
        let manifest = fs::read_to_string(krate.join("Cargo.toml")).unwrap_or_default();
        if !manifest.lines().any(|line| line == "autotests = false") {
            continue;
        }
        checked += 1;
        let tests = krate.join("tests");
        let program = fs::read_to_string(tests.join(PROGRAM).with_extension("rs")).unwrap();
        for name in test_files(&tests) {
            if !program.lines().any(|line| line == format!("mod {name};")) {
                left_out.push(format!(
                    "{}: add `mod {name};`",
                    tests.join("all.rs").display()
                ));
            }
        }
    }
    assert!(checked > 0, "no crate has one program for its tests");
    assert!(
        left_out.is_empty(),
        "these never run:\n{}",
        left_out.join("\n")
    );
}
