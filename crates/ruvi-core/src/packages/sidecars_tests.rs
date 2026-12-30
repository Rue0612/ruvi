//! Plugin sidecars (decision 0025). Releases are served from a local
//! directory through `file://`, so these tests need `git` but no network.

use std::path::Path;
use std::process::Command;

use super::*;
use crate::packages::servers::sha256_file;

const EXECUTABLE: &[u8] = b"#!/bin/sh\necho driver\n";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn sidecar_manifest(asset: &str) -> String {
    format!(
        "[sidecar]\nexecutable = \"driver\"\n\n\
         [release]\nassets = {{ {} = \"{asset}\" }}\n\n\
         [driver]\negress_hosts = [\"api.example.invalid\"]\n",
        current_platform()
    )
}

/// A sidecar repository whose single commit has `manifest_text`, tagged
/// `v0.1.0`. Returns its URL and commit.
fn sidecar_repo(dir: &Path, manifest_text: &str) -> (String, String) {
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "--quiet"]);
    std::fs::write(repo.join(SIDECAR_MANIFEST), manifest_text).unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "v0.1.0"]);
    git(&repo, &["tag", "v0.1.0"]);
    (
        repo.display().to_string(),
        git(&repo, &["rev-parse", "HEAD"]),
    )
}

/// A release directory with `asset` and a `SHA256SUMS` listing it. Returns
/// the `file://` base and the asset's hash.
fn release_dir(dir: &Path, asset: &str) -> (String, String) {
    let release = dir.join("release");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::write(release.join(asset), EXECUTABLE).unwrap();
    let sha = sha256_file(&release.join(asset)).unwrap();
    std::fs::write(release.join("SHA256SUMS"), format!("{sha}  {asset}\n")).unwrap();
    (format!("file://{}", release.display()), sha)
}

fn spec(url: &str) -> SidecarSpec {
    SidecarSpec {
        plugin: "harness".into(),
        name: "claude".into(),
        url: url.into(),
        version: "0.1".into(),
        download: true,
    }
}

fn tagged(rev: &str) -> Resolved {
    Resolved {
        version: Some("0.1.0".into()),
        rev: rev.into(),
        tag: Some("v0.1.0".into()),
    }
}

fn plugin_with(config: &str) -> PluginSpec {
    PluginSpec {
        name: "harness".into(),
        url: "https://github.com/o/harness".into(),
        version: Some("1".into()),
        config: toml::from_str(config).unwrap(),
        ..Default::default()
    }
}

fn decl() -> SidecarsDecl {
    SidecarsDecl {
        config: vec!["agents".into(), "tools".into()],
    }
}

/// A manifest names one key as text or several as a list.
#[test]
fn the_manifest_names_one_key_or_more() {
    let read = |config: &str| toml::from_str::<SidecarsDecl>(&format!("config = {config}"));
    assert_eq!(read("\"agents\"").unwrap().config, ["agents"]);
    assert_eq!(read("[\"agents\", \"tools\"]").unwrap(), decl());
    let err = read("1").unwrap_err().to_string();
    assert!(err.contains("a config key, or a list"), "{err}");
}

/// A sidecar's folder has its name and not its key, so two keys can't share one.
#[test]
fn a_name_is_only_once_in_all_keys() {
    let table = "url = \"https://github.com/o/x\"\nversion = \"1\"\n";
    let plugin = plugin_with(&format!(
        "[tools.terminal]\n{table}[agents.claude]\n{table}[tools.claude]\n{table}"
    ));
    let mut found = sidecar_specs(&plugin, &decl()).into_iter();
    assert_eq!(found.next().unwrap().unwrap().label(), "harness/claude");
    let err = found.next().unwrap().unwrap_err().to_string();
    assert!(err.contains("harness/claude"), "{err}");
    assert!(err.contains("`agents` and `tools`"), "{err}");
    assert_eq!(found.next().unwrap().unwrap().label(), "harness/terminal");
    assert!(found.next().is_none());
}

/// Only tables with a `url` are sidecars, in name order; the others are
/// left to the plugin.
#[test]
fn lists_the_tables_with_a_url() {
    let plugin = plugin_with(
        "[agents.local]\nkind = \"acp\"\ncommand = [\"agent\"]\n\n\
         [agents.zed]\nurl = \"https://github.com/o/zed\"\nversion = \"2\"\n\n\
         [agents.claude]\nurl = \"https://github.com/o/claude\"\nversion = \"0.1\"\n",
    );
    let found: Vec<SidecarSpec> = sidecar_specs(&plugin, &decl())
        .into_iter()
        .map(Result::unwrap)
        .collect();
    let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["claude", "zed"]);
    assert_eq!(found[0].label(), "harness/claude");
    assert_eq!(found[0].version, "0.1");
}

/// The program that a sidecar runs comes with it, unless the user says no.
#[test]
fn download_is_on_unless_it_is_false() {
    let read = |line: &str| {
        let table = "[agents.claude]\nurl = \"https://github.com/o/claude\"\nversion = \"0.1\"\n";
        sidecar_specs(&plugin_with(&format!("{table}{line}\n")), &decl()).remove(0)
    };
    assert!(read("").unwrap().download);
    assert!(!read("download = false").unwrap().download);
    let err = read("download = \"no\"").unwrap_err().to_string();
    assert!(err.contains("`download` must be"), "{err}");
}

/// A sidecar comes from a release, so `version` is required.
#[test]
fn a_sidecar_without_a_version_is_an_error() {
    let plugin = plugin_with("[agents.claude]\nurl = \"https://github.com/o/claude\"\n");
    let found = sidecar_specs(&plugin, &decl());
    let err = found[0].as_ref().unwrap_err().to_string();
    assert!(err.contains("harness/claude"), "{err}");
    assert!(err.contains("version"), "{err}");
}

/// A config without the declared key has no sidecars.
#[test]
fn no_table_no_sidecars() {
    let found = sidecar_specs(&plugin_with("theme = \"dark\"\n"), &decl());
    assert!(matches!(found.as_slice(), []));
}

/// The executable lands in `bin/`, runnable, and the install is recorded
/// with its hash so the lock can pin it.
#[test]
fn installs_the_release_executable_in_bin() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, rev) = sidecar_repo(tmp.path(), &sidecar_manifest("driver-bin"));
    let (base, sha) = release_dir(tmp.path(), "driver-bin");
    let root = tmp.path().join(SIDECARS_DIR);
    let m = install_sidecar_from(&root, &spec(&url), &tagged(&rev), None, Some(&base)).unwrap();
    assert_eq!(m.version, "0.1.0");
    assert_eq!(m.rev, rev);
    assert_eq!(m.binary.sha256, sha);
    let package = root.join("harness").join("claude");
    let program = package.join(BIN_DIR).join("driver");
    assert_eq!(std::fs::read(&program).unwrap(), EXECUTABLE);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = program.metadata().unwrap().permissions().mode();
        assert_ne!(mode & 0o111, 0, "the executable must be runnable");
    }
    assert!(package.join(SOURCE_DIR).join(SIDECAR_MANIFEST).is_file());
    assert_eq!(read_installed(&root, "harness", "claude").unwrap(), m);
    assert_eq!(installed_sidecars(&root), [m]);
}

/// A download that does not match the lock's hash is refused, and nothing
/// is installed.
#[test]
fn a_hash_other_than_the_locked_one_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, rev) = sidecar_repo(tmp.path(), &sidecar_manifest("driver-bin"));
    let (base, _) = release_dir(tmp.path(), "driver-bin");
    let root = tmp.path().join(SIDECARS_DIR);
    let locked = LockedSidecar {
        plugin: "harness".into(),
        name: "claude".into(),
        url: url.clone(),
        version: "0.1.0".into(),
        rev: rev.clone(),
        binaries: [(current_platform(), "0".repeat(64))].into(),
    };
    let err = install_sidecar_from(
        &root,
        &spec(&url),
        &tagged(&rev),
        Some(&locked),
        Some(&base),
    );
    assert!(err.is_err());
    assert!(read_installed(&root, "harness", "claude").is_none());
}

/// A repository without `ruvi-sidecar.toml` is not a sidecar.
#[test]
fn a_repository_without_the_manifest_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, rev) = sidecar_repo(tmp.path(), "");
    std::fs::remove_file(Path::new(&url).join(SIDECAR_MANIFEST)).unwrap();
    git(Path::new(&url), &["commit", "--quiet", "-am", "drop"]);
    let rev2 = git(Path::new(&url), &["rev-parse", "HEAD"]);
    assert_ne!(rev, rev2);
    let (base, _) = release_dir(tmp.path(), "driver-bin");
    let root = tmp.path().join(SIDECARS_DIR);
    let err = install_sidecar_from(&root, &spec(&url), &tagged(&rev2), None, Some(&base))
        .unwrap_err()
        .to_string();
    assert!(err.contains(SIDECAR_MANIFEST), "{err}");
}

/// A sidecar needs a release to download from.
#[test]
fn a_commit_without_a_release_is_not_installable() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join(SIDECARS_DIR);
    let resolved = Resolved {
        version: None,
        rev: "0".repeat(40),
        tag: None,
    };
    let err = install_sidecar_from(
        &root,
        &spec("https://github.com/o/claude"),
        &resolved,
        None,
        None,
    );
    assert!(matches!(err, Err(PackageError::NotInstallable { .. })));
}

/// The executable's name must be a plain file name.
#[test]
fn the_executable_must_be_a_file_name() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path();
    let text = sidecar_manifest("driver-bin").replace("\"driver\"", "\"../driver\"");
    std::fs::write(source.join(SIDECAR_MANIFEST), text).unwrap();
    assert!(SidecarManifestFile::load(source, "harness/claude").is_err());
}
