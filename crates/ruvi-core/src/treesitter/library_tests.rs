use std::path::{Path, PathBuf};

use super::library::open_parser;
use super::{GrammarRegistry, copy_dir, drop_source, install_package, read_manifest};

/// A temporary packages directory with the JSON grammar package installed.
fn packages_with_json() -> (tempfile::TempDir, PathBuf) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json");
    let tmp = tempfile::tempdir().unwrap();
    let manifest = read_manifest(&fixture).unwrap();
    let package = install_package(tmp.path(), &fixture, None, &manifest).unwrap();
    (tmp, package)
}

fn load_json(packages: &Path) -> bool {
    GrammarRegistry::new(Some(packages.to_path_buf()))
        .load("json")
        .is_ok()
}

#[test]
fn a_compiled_package_loads_without_its_source() {
    let (packages, package) = packages_with_json();
    assert!(load_json(packages.path()));
    drop_source(&package).unwrap();
    assert!(!package.join("src").exists());
    assert!(load_json(packages.path()));
}

#[test]
fn a_package_that_is_not_compiled_keeps_its_source() {
    let (packages, package) = packages_with_json();
    drop_source(&package).unwrap();
    assert!(package.join("src/parser.c").is_file());
    assert!(load_json(packages.path()));
}

#[test]
fn a_package_with_neither_source_nor_library_says_how_to_fix_it() {
    let (packages, package) = packages_with_json();
    std::fs::remove_dir_all(package.join("src")).unwrap();
    let error = GrammarRegistry::new(Some(packages.path().to_path_buf()))
        .load("json")
        .unwrap_err();
    assert!(error.to_string().contains("--install-grammar json"));
}

#[test]
fn an_interrupted_drop_is_finished_later() {
    let (packages, package) = packages_with_json();
    assert!(load_json(packages.path()));
    let left_behind = package.join(".src-dropped");
    std::fs::rename(package.join("src"), &left_behind).unwrap();
    drop_source(&package).unwrap();
    assert!(!left_behind.exists());
    assert!(load_json(packages.path()));
}

/// The first start after an upgrade drops the source in the background while
/// the open file loads its grammar. The colors must not depend on who is
/// faster, so this runs the two against each other many times.
#[test]
fn a_parser_opens_while_its_source_is_dropped() {
    const ROUNDS: usize = 300;
    let (packages, package) = packages_with_json();
    assert!(load_json(packages.path()));
    let kept = packages.path().join(".kept");
    copy_dir(&package.join("src"), &kept).unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH;
    std::fs::write(kept.join("scanner.c"), "").unwrap();
    for round in 0..ROUNDS {
        copy_dir(&kept, &package.join("src")).unwrap();
        for file in std::fs::read_dir(package.join("src")).unwrap() {
            let path = file.unwrap().path();
            if path.is_file() {
                let file = std::fs::File::options().write(true).open(path).unwrap();
                file.set_modified(old).unwrap();
            }
        }
        let start = std::sync::Barrier::new(2);
        let opened = std::thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                drop_source(&package).unwrap();
            });
            start.wait();
            open_parser(&package, "json", "json").map(|_| ())
        });
        assert_eq!(opened, Ok(()), "round {round}");
        assert!(!package.join("src").exists());
    }
}
