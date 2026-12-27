use std::path::{Path, PathBuf};

use super::{GrammarRegistry, drop_source, install_package, read_manifest};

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
