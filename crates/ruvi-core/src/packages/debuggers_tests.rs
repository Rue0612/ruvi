use super::*;
use crate::packages::servers::{ServerCatalog, current_platform, sha256_file};

const PLATFORM: &str = "test-platform";

/// A debugger whose release is a script in `dir` that says `version`.
fn spec(dir: &Path, version: &str) -> DebuggerSpec {
    let file = dir.join(format!("release-{version}"));
    std::fs::write(&file, version).unwrap();
    let text = format!(
        "[[debugger]]\nname = \"dbg\"\nversion = \"{version}\"\n\
         [debugger.download.{PLATFORM}]\nurl = \"file://{}\"\nsha256 = \"{}\"\nbin = \"a/dbg\"\n",
        file.display(),
        sha256_file(&file).unwrap()
    );
    parse(&text).unwrap().remove(0)
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn the_built_in_catalog_is_valid_and_has_no_language_server() {
    let debuggers = parse(include_str!("debuggers.toml")).unwrap();
    assert_eq!(debuggers[0].name, "codelldb");
    let servers = ServerCatalog::builtin();
    for spec in debuggers {
        assert!(servers.get(&spec.name).is_none(), "{}", spec.name);
        for download in spec.download.values() {
            assert!(download.url.starts_with("https://"), "{}", download.url);
        }
    }
}

#[test]
fn installs_replaces_and_removes_without_leftovers() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("debuggers");
    let (old, new) = (spec(tmp.path(), "1"), spec(tmp.path(), "2"));
    assert_eq!(program(&dir, &old), None);

    install(&dir, &old, PLATFORM).unwrap();
    let adapter = program(&dir, &old).unwrap();
    assert_eq!(std::fs::read_to_string(&adapter).unwrap(), "1");
    // A newer Ruvi doesn't run the version it no longer pins.
    assert_eq!(program(&dir, &new), None);
    assert_eq!(installed(&dir, "dbg").unwrap().version, "1");

    install(&dir, &new, PLATFORM).unwrap();
    assert_eq!(std::fs::read_to_string(adapter).unwrap(), "2");
    assert!(!store::has_previous(&dir, "dbg"));

    assert!(remove(&dir, "dbg").unwrap());
    assert!(!remove(&dir, "dbg").unwrap());
    assert!(!store::has_previous(&dir, "dbg"));
    assert_eq!(names(&dir), [store::PREV_DIR]);
}

#[test]
fn a_changed_download_installs_nothing_and_keeps_the_old_version() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("debuggers");
    let (old, new) = (spec(tmp.path(), "1"), spec(tmp.path(), "2"));
    install(&dir, &old, PLATFORM).unwrap();
    std::fs::write(tmp.path().join("release-2"), "changed").unwrap();
    let err = install(&dir, &new, PLATFORM).unwrap_err();
    assert!(err.to_string().contains("checksum mismatch"), "{err}");
    assert!(program(&dir, &old).is_some());
    assert_eq!(names(&dir), ["dbg"]);
}

#[test]
fn says_so_when_there_is_no_release_for_the_platform() {
    let tmp = tempfile::tempdir().unwrap();
    let err = install(tmp.path(), &spec(tmp.path(), "1"), "other").unwrap_err();
    assert!(matches!(err, PackageError::NotInstallable { .. }), "{err}");
}

#[test]
fn refuses_entries_that_leave_their_folder_or_are_not_pinned() {
    let entry = |name: &str, url: &str, sha: &str, bin: &str| {
        format!(
            "[[debugger]]\nname = \"{name}\"\nversion = \"1\"\n[debugger.download.p]\n\
             url = \"{url}\"\nsha256 = \"{sha}\"\nbin = \"{bin}\"\n"
        )
    };
    let sha = "a".repeat(64);
    assert!(parse(&entry("d", "https://x", &sha, "b")).is_ok());
    for bad in [
        entry("../d", "https://x", &sha, "b"),
        entry("d", "http://x", &sha, "b"),
        entry("d", "https://x", "abc", "b"),
        entry("d", "https://x", &sha, "../b"),
    ] {
        assert!(parse(&bad).is_err(), "{bad}");
    }
}

#[test]
fn a_manifest_that_points_outside_is_not_an_installed_debugger() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("dbg");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join(MANIFEST), "version = \"1\"\nbin = \"../../sh\"\n").unwrap();
    assert_eq!(installed(tmp.path(), "dbg"), None);
    assert_eq!(installed(tmp.path(), "../dbg"), None);
}

/// Downloads the real thing:
/// `cargo test -p ruvi-core --features treesitter --lib -- --ignored codelldb`.
#[test]
#[ignore = "downloads 56 MB"]
fn the_real_codelldb_installs_and_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let spec = catalog().remove(0);
    install(tmp.path(), &spec, &current_platform()).unwrap();
    let out = std::process::Command::new(program(tmp.path(), &spec).unwrap())
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}
