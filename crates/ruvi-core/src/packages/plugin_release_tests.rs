//! Installing a plugin's prebuilt executable from its release (decision
//! 0014). Releases are served from a local directory through `file://`, so
//! these tests need `git` and `gzip` but no network.

use std::path::Path;
use std::process::Command;

use super::release::{BinaryInstall, github_release_base};
use super::*;
use crate::packages::lock::LockedPlugin;
use crate::packages::plugin_manifest::PluginManifestFile;
use crate::packages::servers::{current_platform, sha256_file};

const PROGRAM: &str = "target/release/store";
const EXECUTABLE: &[u8] = b"#!/bin/sh\necho store\n";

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

fn manifest(asset: &str) -> String {
    format!(
        "[plugin]\nname = \"store\"\nversion = \"1.0.0\"\nprotocol = 1\n\n\
         [run]\ncommand = [\"{PROGRAM}\"]\n\n\
         [release]\nassets = {{ {} = \"{asset}\" }}\n\n\
         [activation]\ncommands = [{{ name = \"Store\" }}]\n",
        current_platform()
    )
}

/// A plugin repository whose single commit has `manifest_text` and the
/// extra `files`, tagged `v1.0.0`. Returns its URL and commit.
fn plugin_repo(dir: &Path, manifest_text: &str, files: &[(&str, &str)]) -> (String, String) {
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "--quiet"]);
    std::fs::write(repo.join("ruvi-plugin.toml"), manifest_text).unwrap();
    for (path, text) in files {
        let path = repo.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "v1"]);
    git(&repo, &["tag", "v1.0.0"]);
    (
        repo.display().to_string(),
        git(&repo, &["rev-parse", "HEAD"]),
    )
}

/// A release directory with `asset` (holding `bytes`) and a `SHA256SUMS`
/// listing it. Returns the `file://` base and the asset's hash.
fn release_dir(dir: &Path, asset: &str, bytes: &[u8]) -> (String, String) {
    let release = dir.join("release");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::write(release.join(asset), bytes).unwrap();
    let sha = sha256_file(&release.join(asset)).unwrap();
    std::fs::write(release.join("SHA256SUMS"), format!("{sha}  {asset}\n")).unwrap();
    (format!("file://{}", release.display()), sha)
}

fn spec(url: &str) -> PluginSpec {
    PluginSpec {
        name: "store".into(),
        url: url.into(),
        version: Some("1".into()),
        ..Default::default()
    }
}

fn tagged(rev: &str) -> Resolved {
    Resolved {
        version: Some("1.0.0".into()),
        rev: rev.into(),
        tag: Some("v1.0.0".into()),
    }
}

fn locked(url: &str, rev: &str, sha: &str) -> LockedPlugin {
    LockedPlugin {
        name: "store".into(),
        url: url.into(),
        version: Some("1.0.0".into()),
        rev: rev.into(),
        binaries: [(current_platform(), sha.to_owned())].into(),
        ..LockedPlugin::default()
    }
}

/// The executable lands where `run.command` points, is runnable, and its
/// hash is recorded so `packages.lock` can pin it.
#[test]
fn installs_the_release_executable_at_the_command_path() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, rev) = plugin_repo(tmp.path(), &manifest("store-bin"), &[]);
    let (base, sha) = release_dir(tmp.path(), "store-bin", EXECUTABLE);
    let root = tmp.path().join("plugins");
    let m = install_plugin_from(&root, &spec(&url), &tagged(&rev), None, Some(&base)).unwrap();
    let binary = m.binary.unwrap();
    assert_eq!(binary.sha256, sha);
    assert_eq!(binary.platform, current_platform());
    let installed = source_dir(&root, "store").join(PROGRAM);
    assert_eq!(std::fs::read(&installed).unwrap(), EXECUTABLE);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = installed.metadata().unwrap().permissions().mode();
        assert_ne!(mode & 0o111, 0, "the executable must be runnable");
    }
    assert_eq!(
        read_manifest(&root, "store")
            .unwrap()
            .binary
            .unwrap()
            .sha256,
        sha
    );
}

/// A `.gz` asset is unpacked to the command path.
#[test]
fn unpacks_a_gzip_asset() {
    let tmp = tempfile::tempdir().unwrap();
    let plain = tmp.path().join("plain");
    std::fs::write(&plain, EXECUTABLE).unwrap();
    let out = Command::new("gzip").arg("-c").arg(&plain).output().unwrap();
    assert!(out.status.success());
    let (url, rev) = plugin_repo(tmp.path(), &manifest("store-bin.gz"), &[]);
    let (base, _) = release_dir(tmp.path(), "store-bin.gz", &out.stdout);
    let root = tmp.path().join("plugins");
    install_plugin_from(&root, &spec(&url), &tagged(&rev), None, Some(&base)).unwrap();
    let installed = source_dir(&root, "store").join(PROGRAM);
    assert_eq!(std::fs::read(installed).unwrap(), EXECUTABLE);
}

/// The hash in `packages.lock` wins over the release's own list: an asset
/// replaced after it was locked is refused, and nothing is installed.
#[test]
fn a_locked_hash_must_match_the_download() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, rev) = plugin_repo(tmp.path(), &manifest("store-bin"), &[]);
    let (base, sha) = release_dir(tmp.path(), "store-bin", EXECUTABLE);
    let root = tmp.path().join("plugins");
    let ok = locked(&url, &rev, &sha);
    install_plugin_from(&root, &spec(&url), &tagged(&rev), Some(&ok), Some(&base)).unwrap();
    store::remove(&root, "store").unwrap();

    let other = locked(&url, &rev, &"0".repeat(64));
    let err = install_plugin_from(&root, &spec(&url), &tagged(&rev), Some(&other), Some(&base))
        .unwrap_err()
        .to_string();
    assert!(err.contains("changed since it was locked"), "{err}");
    assert!(read_manifest(&root, "store").is_none());
}

/// Without a locked hash the release must list one for the asset, and the
/// download must match it.
#[test]
fn the_release_checksum_list_must_cover_the_asset() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, rev) = plugin_repo(tmp.path(), &manifest("store-bin"), &[]);
    let (base, _) = release_dir(tmp.path(), "store-bin", EXECUTABLE);
    let release = tmp.path().join("release");
    let root = tmp.path().join("plugins");

    std::fs::write(
        release.join("SHA256SUMS"),
        format!("{}  other\n", "a".repeat(64)),
    )
    .unwrap();
    let err = install_plugin_from(&root, &spec(&url), &tagged(&rev), None, Some(&base))
        .unwrap_err()
        .to_string();
    assert!(err.contains("no checksum for `store-bin`"), "{err}");

    std::fs::write(
        release.join("SHA256SUMS"),
        format!("{} *store-bin\n", "a".repeat(64)),
    )
    .unwrap();
    let err = install_plugin_from(&root, &spec(&url), &tagged(&rev), None, Some(&base))
        .unwrap_err()
        .to_string();
    assert!(err.contains("checksum mismatch"), "{err}");
    assert!(read_manifest(&root, "store").is_none());
}

/// The executable never replaces a file of the repository or escapes it
/// through a symbolic link.
#[test]
fn the_command_path_must_be_free_and_inside_the_plugin() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, rev) = plugin_repo(tmp.path(), &manifest("store-bin"), &[(PROGRAM, "repo")]);
    let (base, _) = release_dir(tmp.path(), "store-bin", EXECUTABLE);
    let root = tmp.path().join("plugins");
    let err = install_plugin_from(&root, &spec(&url), &tagged(&rev), None, Some(&base))
        .unwrap_err()
        .to_string();
    assert!(err.contains("is a file of the repository"), "{err}");

    #[cfg(unix)]
    {
        let tmp = tempfile::tempdir().unwrap();
        let (url, rev) = plugin_repo(tmp.path(), &manifest("store-bin"), &[]);
        let repo = tmp.path().join("repo");
        std::os::unix::fs::symlink(tmp.path(), repo.join("target")).unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "--quiet", "-m", "link"]);
        let rev2 = git(&repo, &["rev-parse", "HEAD"]);
        assert_ne!(rev, rev2);
        let (base, _) = release_dir(tmp.path(), "store-bin", EXECUTABLE);
        let root = tmp.path().join("plugins");
        let err = install_plugin_from(&root, &spec(&url), &tagged(&rev2), None, Some(&base))
            .unwrap_err()
            .to_string();
        assert!(err.contains("symbolic link"), "{err}");
    }
}

/// A `rev` pin has no release, so only the source is installed (that is how
/// a plugin's developer tries an unreleased commit). A release needs a
/// GitHub URL and a build for this platform.
#[test]
fn refuses_what_has_no_release_to_download() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, rev) = plugin_repo(tmp.path(), &manifest("store-bin"), &[]);
    let root = tmp.path().join("plugins");
    let untagged = Resolved {
        tag: None,
        ..tagged(&rev)
    };
    let m = install_plugin(&root, &spec(&url), &untagged, None).unwrap();
    assert!(m.binary.is_none());
    assert!(!source_dir(&root, "store").join(PROGRAM).exists());
    let err = install_plugin(&root, &spec(&url), &tagged(&rev), None).unwrap_err();
    assert!(
        err.to_string().contains("not a github.com repository"),
        "{err}"
    );

    let other_platform = manifest("store-bin").replace(&current_platform(), "riscv64-plan9");
    let tmp = tempfile::tempdir().unwrap();
    let (url, rev) = plugin_repo(tmp.path(), &other_platform, &[]);
    let (base, _) = release_dir(tmp.path(), "store-bin", EXECUTABLE);
    let err = install_plugin_from(&root, &spec(&url), &tagged(&rev), None, Some(&base))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("no build for") && err.contains("riscv64-plan9"),
        "{err}"
    );
}

/// A script plugin without `[release]` installs its source only, as before.
#[test]
fn plugins_without_a_release_install_their_source_only() {
    let tmp = tempfile::tempdir().unwrap();
    let script = "[plugin]\nname = \"store\"\nversion = \"1.0.0\"\nprotocol = 1\n\n\
                  [run]\ncommand = [\"bin/store.sh\"]\n";
    let (url, rev) = plugin_repo(tmp.path(), script, &[("bin/store.sh", "echo")]);
    let root = tmp.path().join("plugins");
    let m = install_plugin(&root, &spec(&url), &tagged(&rev), None).unwrap();
    assert!(m.binary.is_none());
}

#[test]
fn release_urls_come_from_github_repositories_only() {
    let want = Some("https://github.com/Rue0612/ruvi-mcp/releases/download/v0.2.0".to_owned());
    for url in [
        "https://github.com/Rue0612/ruvi-mcp",
        "https://github.com/Rue0612/ruvi-mcp.git",
        "https://github.com/Rue0612/ruvi-mcp/",
        "ssh://git@github.com/Rue0612/ruvi-mcp.git",
        "git@github.com:Rue0612/ruvi-mcp.git",
    ] {
        assert_eq!(github_release_base(url, "v0.2.0"), want, "{url}");
    }
    for url in [
        "https://gitlab.com/Rue0612/ruvi-mcp",
        "https://github.com/Rue0612",
        "https://github.com/Rue0612/ruvi-mcp/tree/main",
        "https://github.com/../x",
        "/home/rue/ruvi-mcp",
    ] {
        assert_eq!(github_release_base(url, "v0.2.0"), None, "{url}");
    }
    assert_eq!(github_release_base("https://github.com/a/b", "../x"), None);
}

/// The error for a missing platform names the ones the plugin publishes.
#[test]
fn binary_install_reports_the_platforms_the_plugin_has() {
    let tmp = tempfile::tempdir().unwrap();
    let file = PluginManifestFile::parse(&manifest("store-bin"), "store").unwrap();
    let release = file.release.unwrap();
    let err = BinaryInstall {
        name: "store",
        release: &release,
        program: PROGRAM,
        base: "file:///nowhere",
        platform: "riscv64-plan9",
        locked_sha256: None,
    }
    .run(tmp.path(), tmp.path())
    .unwrap_err()
    .to_string();
    assert!(err.contains(&current_platform()), "{err}");
}
