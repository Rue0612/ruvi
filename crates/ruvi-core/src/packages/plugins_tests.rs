use std::process::Command;

use super::*;

fn spec(url: &str, rev: &str) -> PluginSpec {
    PluginSpec {
        name: "harness".into(),
        url: url.into(),
        rev: rev.into(),
    }
}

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
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[test]
fn entries_are_validated_before_anything_runs() {
    let hash = "a".repeat(40);
    assert!(spec("https://example.com/p.git", &hash).validate().is_ok());
    assert!(spec("git@example.com:o/p.git", &hash).validate().is_ok());
    assert!(spec("/srv/p", &hash).validate().is_ok());
    for bad_url in [
        "http://example.com/p",
        "ext::sh -c touch /tmp/x",
        "--upload-pack=x",
        "relative/path",
        "https://exa mple.com/p",
        "file.txt",
    ] {
        assert!(spec(bad_url, &hash).validate().is_err(), "{bad_url}");
    }
    for bad_rev in ["main", "v1.0", &hash[..39], &"g".repeat(40)] {
        let err = spec("https://example.com/p", bad_rev)
            .validate()
            .unwrap_err();
        assert!(err.to_string().contains("40-character"), "{err}");
    }
    for bad_name in ["", ".prev", "-x", "a/b", "../x", "a b"] {
        let mut s = spec("https://example.com/p", &hash);
        s.name = bad_name.into();
        assert!(s.validate().is_err(), "{bad_name}");
    }
}

#[test]
fn install_fetches_the_pinned_commit_and_runs_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "--quiet"]);
    // Files that would run code if anything built or ran the plugin.
    std::fs::write(
        repo.join("build.rs"),
        "fn main(){std::fs::write(\"/tmp/ruvi-ran\",\"x\").unwrap();}",
    )
    .unwrap();
    std::fs::write(repo.join("one"), "1").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "one"]);
    let rev1 = git(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("one"), "2").unwrap();
    git(&repo, &["commit", "--quiet", "-am", "two"]);
    let rev2 = git(&repo, &["rev-parse", "HEAD"]);

    let root = tmp.path().join("plugins");
    let url = repo.display().to_string();
    let m = install_plugin(&root, &spec(&url, &rev1)).unwrap();
    assert_eq!(m.rev, rev1);
    assert_eq!(read_manifest(&root, "harness").unwrap(), m);
    assert_eq!(
        std::fs::read_to_string(source_dir(&root, "harness").join("one")).unwrap(),
        "1"
    );
    // Source only: no target directory, no build output.
    assert!(!source_dir(&root, "harness").join("target").exists());

    // Moving to another commit keeps the old one for rollback.
    install_plugin(&root, &spec(&url, &rev2)).unwrap();
    assert_eq!(
        std::fs::read_to_string(source_dir(&root, "harness").join("one")).unwrap(),
        "2"
    );
    assert!(store::restore_previous(&root, "harness").unwrap());
    assert_eq!(read_manifest(&root, "harness").unwrap().rev, rev1);

    // A commit that does not exist fails and leaves the install as it was.
    let err = install_plugin(&root, &spec(&url, &"c".repeat(40))).unwrap_err();
    assert!(matches!(err, PackageError::Git { .. }), "{err}");
    assert_eq!(read_manifest(&root, "harness").unwrap().rev, rev1);
    // No staging leftovers.
    let leftovers: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(".staging-"))
        .collect();
    assert!(leftovers.is_empty());
}
