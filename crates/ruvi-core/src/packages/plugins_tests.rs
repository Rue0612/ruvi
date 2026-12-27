use std::process::Command;

use super::*;
use crate::packages::lock::LockedPlugin;
use crate::sandbox::ProjectRoot;

fn spec(url: &str, rev: &str) -> PluginSpec {
    PluginSpec {
        name: "harness".into(),
        url: url.into(),
        version: None,
        rev: Some(rev.into()),
        ..Default::default()
    }
}

fn resolved(rev: &str) -> Resolved {
    Resolved {
        version: None,
        rev: rev.into(),
        tag: None,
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
    // Exactly one of `version` and `rev`; the version must parse.
    let mut both = spec("https://example.com/p", &hash);
    both.version = Some("1".into());
    assert!(
        both.validate()
            .unwrap_err()
            .to_string()
            .contains("not both")
    );
    let mut neither = spec("https://example.com/p", &hash);
    neither.rev = None;
    assert!(
        neither
            .validate()
            .unwrap_err()
            .to_string()
            .contains("needs")
    );
    neither.version = Some("1.2".into());
    assert!(neither.validate().is_ok());
    neither.version = Some("one".into());
    assert!(neither.validate().is_err());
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
    let m = install_plugin(&root, &spec(&url, &rev1), &resolved(&rev1), None).unwrap();
    assert_eq!(m.rev, rev1);
    assert_eq!(read_manifest(&root, "harness").unwrap(), m);
    assert_eq!(
        std::fs::read_to_string(source_dir(&root, "harness").join("one")).unwrap(),
        "1"
    );
    // Source only: no target directory, no build output.
    assert!(!source_dir(&root, "harness").join("target").exists());

    // Moving to another commit keeps the old one for rollback.
    install_plugin(&root, &spec(&url, &rev2), &resolved(&rev2), None).unwrap();
    assert_eq!(
        std::fs::read_to_string(source_dir(&root, "harness").join("one")).unwrap(),
        "2"
    );
    assert!(store::restore_previous(&root, "harness").unwrap());
    assert_eq!(read_manifest(&root, "harness").unwrap().rev, rev1);

    // A commit that does not exist fails and leaves the install as it was.
    let err = install_plugin(
        &root,
        &spec(&url, &"c".repeat(40)),
        &resolved(&"c".repeat(40)),
        None,
    )
    .unwrap_err();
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

#[test]
fn ls_remote_output_gives_semver_releases_with_annotated_tags_peeled() {
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    let c = "c".repeat(40);
    let out = format!(
        "{a}\trefs/tags/v1.0.0\n{b}\trefs/tags/v1.1.0\n{c}\trefs/tags/v1.1.0^{{}}\n\
         {a}\trefs/tags/latest\n{a}\trefs/tags/2.0.0-rc.1\n{a}\trefs/heads/main\n"
    );
    let releases = parse_releases(&out);
    let seen: Vec<_> = releases
        .iter()
        .map(|(v, t)| (v.to_string(), t.rev.clone()))
        .collect();
    assert_eq!(
        seen,
        [
            ("1.0.0".to_owned(), a.clone()),
            ("1.1.0".to_owned(), c),
            ("2.0.0-rc.1".to_owned(), a),
        ]
    );
}

#[test]
fn resolve_picks_the_newest_match_skips_prereleases_and_follows_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "--quiet"]);
    let mut revs = Vec::new();
    for (i, tag) in ["v1.0.0", "v1.1.0", "v2.0.0", "v2.1.0-beta.1"]
        .iter()
        .enumerate()
    {
        std::fs::write(repo.join("f"), i.to_string()).unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "--quiet", "-m", tag]);
        git(&repo, &["tag", "-a", "-m", tag, tag]);
        revs.push(git(&repo, &["rev-parse", "HEAD"]));
    }
    let url = repo.display().to_string();
    let with = |req: &str| PluginSpec {
        name: "harness".into(),
        url: url.clone(),
        version: Some(req.into()),
        rev: None,
        ..Default::default()
    };
    let pick = |req: &str| resolve(&with(req), None, false).map(|r| (r.version, r.rev));
    // `1` is `^1`, `2` stays on the stable 2.0.0 (prereleases are not matched).
    assert_eq!(pick("1").unwrap(), (Some("1.1.0".into()), revs[1].clone()));
    assert_eq!(pick("2").unwrap(), (Some("2.0.0".into()), revs[2].clone()));
    assert_eq!(
        pick("=1.0.0").unwrap(),
        (Some("1.0.0".into()), revs[0].clone())
    );
    assert_eq!(pick(">=1, <2").unwrap().0.as_deref(), Some("1.1.0"));
    let err = pick("3").unwrap_err().to_string();
    assert!(
        err.contains("no release matches") && err.contains("1.0.0"),
        "{err}"
    );

    // A locked release that still fits is kept, newest or not decides updates.
    let lock = LockedPlugin {
        name: "harness".into(),
        url: url.clone(),
        version: Some("1.0.0".into()),
        rev: revs[0].clone(),
        ..LockedPlugin::default()
    };
    let kept = resolve(&with("1"), Some(&lock), false).unwrap();
    assert_eq!(kept.version.as_deref(), Some("1.0.0"));
    // The tag name is kept, so the release's files can be downloaded.
    assert_eq!(kept.tag.as_deref(), Some("v1.0.0"));
    let moved = resolve(&with("1"), Some(&lock), true).unwrap();
    assert_eq!(moved.version.as_deref(), Some("1.1.0"));
    // A requirement the lock no longer satisfies re-resolves.
    let again = resolve(&with("2"), Some(&lock), false).unwrap();
    assert_eq!(again.version.as_deref(), Some("2.0.0"));
    // The lock says 1.0.0 is another commit: the tag moved.
    let bad = LockedPlugin {
        rev: revs[3].clone(),
        ..lock
    };
    let err = resolve(&with("1"), Some(&bad), false)
        .unwrap_err()
        .to_string();
    assert!(err.contains("was moved") && err.contains("1.0.0"), "{err}");
}

/// `env` lists variable names only; anything else (`=`, spaces, an empty
/// name) is refused so it cannot change the plugin's environment in
/// unexpected ways.
#[test]
fn env_names_are_validated() {
    let hash = "a".repeat(40);
    let mut entry = spec("https://example.com/p", &hash);
    entry.env = vec!["ANTHROPIC_API_KEY".into()];
    assert!(entry.validate().is_ok());
    for bad in ["", "A=B", "A B", "1A"] {
        entry.env = vec![bad.into()];
        let err = entry.validate().unwrap_err();
        assert!(err.to_string().contains("env:"), "{bad:?}: {err}");
    }
}

#[test]
fn allow_unsandboxed_is_off_unless_set() {
    // The Windows opt-in (decision 0006) is read from the entry under the
    // documented key, and a plain entry leaves it off.
    let entry = |extra: &str| -> PluginSpec {
        toml::from_str(&format!(
            "name = \"a\"\nurl = \"https://example.com/a\"\nversion = \"1\"\n{extra}"
        ))
        .expect("valid entry")
    };
    assert!(!entry("").allow_unsandboxed);
    let key = crate::sandbox::ALLOW_UNSANDBOXED_KEY;
    assert!(entry(&format!("{key} = true")).allow_unsandboxed);
}

#[test]
fn sites_are_read_strictly_and_a_project_can_replace_them() {
    let entry = |sites: &str| {
        toml::from_str::<PluginSpec>(&format!(
            "name = \"a\"\nurl = \"https://example.com/a\"\nversion = \"1\"\n{sites}"
        ))
    };
    assert_eq!(entry("").unwrap().sites, []);
    let spec = entry(
        "sites = [\"API.example.com\"]\n\
         [[projects]]\npath = \"/work\"\nsites = []\n\
         [[projects]]\npath = \"/other\"\nenv = []",
    )
    .unwrap();
    let names = |root: &str| -> Vec<String> {
        let resolved = spec.resolved_for_project(&ProjectRoot::new(Path::new(root)));
        resolved.sites.iter().map(ToString::to_string).collect()
    };
    assert_eq!(names("/elsewhere"), ["api.example.com"]);
    assert_eq!(names("/other"), ["api.example.com"]);
    assert_eq!(names("/work"), [""; 0]);
    for bad in [
        "*.example.com",
        "https://example.com",
        "localhost",
        "10.0.0.1",
    ] {
        let error = entry(&format!("sites = [\"{bad}\"]")).unwrap_err();
        assert!(error.to_string().contains(&format!("`{bad}`")), "{error}");
    }
}

#[test]
fn project_overrides_match_longest_prefix_and_shallow_merge_config() {
    let raw = r#"
name = "harness"
url = "https://example.com/harness"
version = "1.0"
allow = ["ui", "editor-read"]
env = ["BASE_KEY"]

[config]
model = "default-model"
retries = 2
nested = { a = 1, b = 2 }

[[projects]]
path = "/work"
allow = ["ui", "editor-read", "project-read"]
config = { model = "work-model", nested = { a = 99 }, extra = true }

[[projects]]
path = "/work/secret"
allow = ["ui", "editor-read", "review", "git-write"]
env = ["SECRET_KEY"]
config = { model = "secret-model" }
"#;
    let spec: PluginSpec = toml::from_str(raw).expect("valid plugin spec");
    assert!(spec.validate().is_ok());

    // Outside any override: global values stay intact.
    let outside = spec.resolved_for_project(&ProjectRoot::new(Path::new("/other/repo")));
    assert_eq!(outside.allow, [Capability::Ui, Capability::EditorRead]);
    assert_eq!(outside.env, ["BASE_KEY"]);
    assert_eq!(outside.config["model"].as_str(), Some("default-model"));
    assert_eq!(outside.config["retries"].as_integer(), Some(2));

    // Component boundary: `/work2` must NOT match `/work`.
    let sibling = spec.resolved_for_project(&ProjectRoot::new(Path::new("/work2/repo")));
    assert_eq!(sibling.allow, [Capability::Ui, Capability::EditorRead]);

    // Matching `/work/app`: inherits global `env`, replaces `allow`, shallow-merges `config`.
    let work_app = spec.resolved_for_project(&ProjectRoot::new(Path::new("/work/app")));
    assert_eq!(
        work_app.allow,
        [
            Capability::Ui,
            Capability::EditorRead,
            Capability::ProjectRead
        ]
    );
    assert_eq!(work_app.env, ["BASE_KEY"]);
    assert_eq!(work_app.config["model"].as_str(), Some("work-model"));
    assert_eq!(work_app.config["retries"].as_integer(), Some(2));
    assert_eq!(work_app.config["extra"].as_bool(), Some(true));
    // Shallow merge replaces top-level `nested` table wholesale.
    let nested = work_app.config["nested"].as_table().unwrap();
    assert_eq!(nested.get("a").and_then(toml::Value::as_integer), Some(99));
    assert!(!nested.contains_key("b"));

    // Longest prefix wins: `/work/secret/sub` picks `/work/secret`, not `/work`.
    let secret = spec.resolved_for_project(&ProjectRoot::new(Path::new("/work/secret/sub")));
    assert_eq!(
        secret.allow,
        [
            Capability::Ui,
            Capability::EditorRead,
            Capability::Review,
            Capability::GitWrite,
        ]
    );
    assert_eq!(secret.env, ["SECRET_KEY"]);
    assert_eq!(secret.config["model"].as_str(), Some("secret-model"));
    assert_eq!(secret.config["retries"].as_integer(), Some(2));
    assert!(!secret.config.contains_key("extra"));
}

#[test]
fn project_overrides_validate_paths_and_env_names() {
    let hash = "a".repeat(40);
    let mut entry = spec("https://example.com/p", &hash);
    entry.projects = vec![PluginProjectOverride {
        path: "relative/dir".into(),
        ..PluginProjectOverride::default()
    }];
    assert!(entry.validate().is_err());

    entry.projects = vec![PluginProjectOverride {
        path: "~/projects/ruvi".into(),
        env: Some(vec!["BAD=NAME".into()]),
        ..PluginProjectOverride::default()
    }];
    assert!(entry.validate().is_err());

    entry.projects = vec![PluginProjectOverride {
        path: "~/projects/ruvi".into(),
        env: Some(vec!["GOOD_NAME".into()]),
        ..PluginProjectOverride::default()
    }];
    assert!(entry.validate().is_ok());
}

/// Why: a project keeps its own permissions while Ruvi is open.
#[cfg(unix)]
#[test]
fn overrides_follow_the_project_that_was_opened() {
    let dir = tempfile::tempdir().unwrap();
    let (project, trusted) = (dir.path().join("project"), dir.path().join("trusted"));
    std::fs::create_dir(&project).unwrap();
    std::fs::create_dir(&trusted).unwrap();
    let spec = PluginSpec {
        name: "demo".to_owned(),
        projects: vec![PluginProjectOverride {
            path: trusted.to_str().unwrap().to_owned(),
            env: Some(vec!["TOKEN".to_owned()]),
            ..PluginProjectOverride::default()
        }],
        ..PluginSpec::default()
    };
    let opened = ProjectRoot::new(&project);
    std::fs::remove_dir(&project).unwrap();
    std::os::unix::fs::symlink(&trusted, &project).unwrap();
    assert_eq!(spec.resolved_for_project(&opened).env, [] as [String; 0]);
    let reopened = ProjectRoot::new(&project);
    assert_eq!(spec.resolved_for_project(&reopened).env, ["TOKEN"]);
}
