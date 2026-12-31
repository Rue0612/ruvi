use std::path::{Path, PathBuf};
use std::process::Command;

use super::{
    Catalog, ExtraQueries, GitSource, GrammarSpec, PackageError, QuerySource, grammar_is_current,
    install_grammar_pinned, install_grammars_pinned, install_grammars_staged, outdated_grammars,
    plugins, store, valid_name,
};
use crate::treesitter::{GrammarRegistry, PACKAGE_FORMAT, install_package, read_manifest};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json")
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
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A local git repository holding the JSON grammar under `grammars/json`.
/// Returns `(tempdir, repo path, commit hash)`.
pub(super) fn grammar_repo() -> (tempfile::TempDir, PathBuf, String) {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    copy_dir(&fixture(), &repo.join("grammars/json"));
    std::fs::write(repo.join("LICENSE"), "MIT").unwrap();
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "grammar"]);
    let rev = git(&repo, &["rev-parse", "HEAD"]);
    (tmp, repo, rev)
}

pub(super) fn spec(name: &str, repo: &Path, rev: &str) -> GrammarSpec {
    GrammarSpec {
        name: name.into(),
        git: GitSource {
            url: repo.display().to_string(),
            rev: rev.into(),
            tag: None,
        },
        path: Some("grammars/json".into()),
        file_types: vec!["json".into()],
        ..GrammarSpec::default()
    }
}

pub(super) fn catalog_of(specs: Vec<GrammarSpec>) -> Catalog {
    let mut catalog = Catalog::default();
    for s in specs {
        catalog.grammars.insert(s.name.clone(), s);
    }
    catalog
}

#[test]
fn builtin_catalog_parses_and_pins_full_commits() {
    let catalog = Catalog::builtin();
    for name in [
        "rust",
        "toml",
        "lua",
        "markdown",
        "markdown_inline",
        "c",
        "cpp",
    ] {
        assert!(catalog.grammar(name).is_some(), "{name} missing");
    }
    for name in catalog.grammar_names() {
        let spec = catalog.grammar(name).unwrap();
        assert_eq!(spec.git.rev.len(), 40, "{name}");
        assert!(spec.git.url.starts_with("https://github.com/"), "{name}");
        // Every dependency must itself be in the catalog.
        catalog.grammar_install_order(name).unwrap();
    }
    let order: Vec<&str> = catalog
        .grammar_install_order("cpp")
        .unwrap()
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(order, ["c", "cpp"]);
}

#[test]
fn user_catalog_overrides_and_rejects_bad_names() {
    let mut catalog = Catalog::builtin();
    let user = Catalog::from_toml(
        r#"
[[grammar]]
name = "rust"
url = "https://example.invalid/rust"
rev = "0123456789012345678901234567890123456789"
file_types = ["rs"]
"#,
    )
    .unwrap();
    catalog.merge(user);
    assert_eq!(
        catalog.grammar("rust").unwrap().git.url,
        "https://example.invalid/rust"
    );
    for bad_name in [
        "", ".", "..", "...", "a.b", "-foo", "../x", "a b", "a/b", "né",
    ] {
        assert!(!valid_name(bad_name), "valid_name({bad_name:?})");
        assert!(
            !plugins::valid_name(bad_name),
            "plugins::valid_name({bad_name:?})"
        );
        let toml = format!("[[grammar]]\nname = \"{bad_name}\"\nurl = \"u\"\nrev = \"r\"\n");
        assert!(
            matches!(Catalog::from_toml(&toml), Err(PackageError::Catalog(_))),
            "Catalog::from_toml({bad_name:?})"
        );
    }
    assert!(valid_name("rust_analyzer"));
    assert!(plugins::valid_name("lua-ls"));
    assert!(Catalog::from_toml("[[grammar]]\nname = \"x\"\nbogus = 1\n").is_err());
}

#[test]
fn install_order_puts_dependencies_first_and_survives_cycles() {
    let mk = |name: &str, deps: &[&str]| GrammarSpec {
        name: name.into(),
        requires: deps.iter().map(|d| (*d).to_owned()).collect(),
        ..GrammarSpec::default()
    };
    let catalog = catalog_of(vec![mk("a", &["b", "c"]), mk("b", &["c"]), mk("c", &["a"])]);
    let order: Vec<&str> = catalog
        .grammar_install_order("a")
        .unwrap()
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(order.len(), 3);
    assert_eq!(order.last(), Some(&"a"));
    assert!(matches!(
        catalog_of(vec![mk("a", &["zzz"])]).grammar_install_order("a"),
        Err(PackageError::Unknown(n)) if n == "zzz"
    ));
}

#[test]
fn installs_a_pinned_grammar_from_git_and_compiles_it() {
    let (_tmp, repo, rev) = grammar_repo();
    let packages = tempfile::tempdir().unwrap();
    let catalog = catalog_of(vec![spec("json", &repo, &rev)]);

    let installed = install_grammar_pinned(&catalog, packages.path(), "json", None).unwrap();
    assert_eq!(installed, ["json"]);
    let dir = packages.path().join("json");
    assert_eq!(read_manifest(&dir).unwrap().file_types, ["json"]);
    assert!(dir.join("queries/highlights.scm").is_file());
    assert!(
        dir.join("lib").read_dir().unwrap().next().is_some(),
        "compiled at install time"
    );
    assert!(!dir.join("src").exists(), "only a rebuild needs the source");
    // No leftover checkout directories.
    let leftovers: Vec<_> = std::fs::read_dir(packages.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(".fetch-"))
        .collect();
    assert!(leftovers.is_empty());

    let registry = GrammarRegistry::new(Some(packages.path().to_path_buf()));
    assert_eq!(
        registry.detect(Path::new("x.json")).as_deref(),
        Some("json")
    );
}

#[test]
fn reinstalling_drops_the_source_the_previous_version_kept() {
    let (_tmp, repo, rev) = grammar_repo();
    let packages = tempfile::tempdir().unwrap();
    let catalog = catalog_of(vec![spec("json", &repo, &rev)]);
    install_grammar_pinned(&catalog, packages.path(), "json", None).unwrap();
    // As installed by an earlier Ruvi, which kept `src/`.
    let old_src = packages.path().join("json/src");
    std::fs::create_dir(&old_src).unwrap();
    std::fs::write(old_src.join("parser.c"), "").unwrap();

    install_grammar_pinned(&catalog, packages.path(), "json", None).unwrap();

    let previous = store::prev_path(packages.path(), "json");
    assert!(previous.join("lib").is_dir());
    assert!(!previous.join("src").exists());
}

#[test]
fn inherited_highlights_are_appended() {
    let (_tmp, repo, rev) = grammar_repo();
    let packages = tempfile::tempdir().unwrap();
    // `jsonx` reuses the JSON parser but ships no queries of its own.
    let child = GrammarSpec {
        symbol: Some("json".into()),
        queries: Some("none".into()),
        inherits: vec!["json".into()],
        file_types: vec!["jsonx".into()],
        ..spec("jsonx", &repo, &rev)
    };
    let catalog = catalog_of(vec![spec("json", &repo, &rev), child]);
    let installed = install_grammar_pinned(&catalog, packages.path(), "jsonx", None).unwrap();
    assert_eq!(installed, ["json", "jsonx"]);

    let registry = GrammarRegistry::new(Some(packages.path().to_path_buf()));
    let config = registry.load("jsonx").unwrap();
    assert!(config.highlights().capture_names().contains(&"number"));
}

#[test]
fn rejects_wrong_revisions_and_escaping_paths() {
    let (_tmp, repo, _rev) = grammar_repo();
    let packages = tempfile::tempdir().unwrap();

    let short = catalog_of(vec![spec("json", &repo, "HEAD")]);
    assert!(matches!(
        install_grammar_pinned(&short, packages.path(), "json", None),
        Err(PackageError::Git { .. })
    ));

    let missing = catalog_of(vec![spec("json", &repo, &"0".repeat(40))]);
    assert!(install_grammar_pinned(&missing, packages.path(), "json", None).is_err());

    let escaping = GrammarSpec {
        path: Some("../../etc".into()),
        ..spec("json", &repo, &git(&repo, &["rev-parse", "HEAD"]))
    };
    assert!(matches!(
        install_grammar_pinned(&catalog_of(vec![escaping]), packages.path(), "json", None),
        Err(PackageError::Install { .. })
    ));
    assert!(!packages.path().join("json").exists());
}

/// A local "nvim-treesitter-like" repo with `runtime/queries/<lang>/folds.scm`.
fn query_repo(root: &Path) -> (PathBuf, String) {
    let repo = root.join("queries-repo");
    let q = repo.join("runtime/queries");
    std::fs::create_dir_all(q.join("jsonx")).unwrap();
    std::fs::create_dir_all(q.join("base")).unwrap();
    std::fs::create_dir_all(q.join("json")).unwrap();
    std::fs::write(
        q.join("jsonx/folds.scm"),
        "; inherits: (base)\n\n[(array)] @fold\n",
    )
    .unwrap();
    std::fs::write(q.join("base/folds.scm"), "[(object)] @fold\n").unwrap();
    std::fs::write(q.join("json/folds.scm"), "(should_not_be_used) @fold\n").unwrap();
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "queries"]);
    let rev = git(&repo, &["rev-parse", "HEAD"]);
    (repo, rev)
}

#[test]
fn missing_fold_queries_come_from_the_query_source_with_inherits() {
    let (tmp, repo, rev) = grammar_repo();
    let (qrepo, qrev) = query_repo(tmp.path());
    let packages = tempfile::tempdir().unwrap();
    let jsonx = GrammarSpec {
        symbol: Some("json".into()),
        inherits: vec!["json".into()],
        queries: Some("none".into()),
        ..spec("jsonx", &repo, &rev)
    };
    let mut catalog = catalog_of(vec![spec("json", &repo, &rev), jsonx]);
    catalog.queries = Some(QuerySource {
        git: GitSource {
            url: qrepo.display().to_string(),
            rev: qrev,
            tag: None,
        },
        path: "runtime/queries".into(),
        files: vec!["folds.scm".into(), "../evil.scm".into()],
    });
    install_grammar_pinned(&catalog, packages.path(), "jsonx", None).unwrap();

    // The grammar repo's own folds.scm wins over the query source.
    let own = std::fs::read_to_string(packages.path().join("json/queries/folds.scm")).unwrap();
    assert!(!own.contains("should_not_be_used"));
    // jsonx had none, so it was copied with its `; inherits:` parent inlined.
    let copied = std::fs::read_to_string(packages.path().join("jsonx/queries/folds.scm")).unwrap();
    assert!(
        copied.contains("(object)") && copied.contains("(array)"),
        "{copied}"
    );
    assert!(!packages.path().join("evil.scm").exists());
    let leftovers = std::fs::read_dir(packages.path())
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().starts_with(".fetch"));
    assert!(!leftovers);

    let registry = GrammarRegistry::new(Some(packages.path().to_path_buf()));
    assert!(registry.load("jsonx").unwrap().folds().is_some());
}

/// A package installed before fold queries existed (no format stamp, no
/// `folds.scm`) is reported as outdated, and updating it backfills the
/// queries and stamps the current format.
#[test]
fn old_format_packages_are_detected_and_updated() {
    let (tmp, repo, rev) = grammar_repo();
    let (qrepo, qrev) = query_repo(tmp.path());
    let packages = tempfile::tempdir().unwrap();
    let jsonx = GrammarSpec {
        symbol: Some("json".into()),
        queries: Some("none".into()),
        ..spec("jsonx", &repo, &rev)
    };
    let mut catalog = catalog_of(vec![jsonx.clone()]);
    catalog.queries = Some(QuerySource {
        git: GitSource {
            url: qrepo.display().to_string(),
            rev: qrev,
            tag: None,
        },
        path: "runtime/queries".into(),
        files: vec!["folds.scm".into()],
    });

    // Simulate an install made by an older Ruvi: plain package, no stamp, no folds.
    let old = install_package(
        packages.path(),
        &fixture(),
        Some(&tmp.path().join("no-queries")),
        &jsonx.manifest(),
    )
    .unwrap();
    // A package the catalog doesn't know can't be reinstalled and is left alone.
    let mut foreign = jsonx.manifest();
    foreign.name = "handmade".into();
    install_package(packages.path(), &fixture(), None, &foreign).unwrap();
    assert_eq!(read_manifest(&old).unwrap().format, 0);
    assert!(!old.join("queries/folds.scm").exists());
    assert_eq!(outdated_grammars(&catalog, packages.path()), vec!["jsonx"]);

    let updated = install_grammar_pinned(&catalog, packages.path(), "jsonx", None).unwrap();
    assert_eq!(updated, vec!["jsonx"]);
    assert_eq!(read_manifest(&old).unwrap().format, PACKAGE_FORMAT);
    assert!(old.join("queries/folds.scm").is_file());
    assert_eq!(
        outdated_grammars(&catalog, packages.path()),
        [] as [&str; 0]
    );
    let registry = GrammarRegistry::new(Some(packages.path().to_path_buf()));
    assert!(registry.load("jsonx").unwrap().folds().is_some());
}

/// A failed query backfill removes the package instead of leaving a
/// half-installed one that looks current.
#[test]
fn failed_install_leaves_no_package_behind() {
    let (_tmp, repo, rev) = grammar_repo();
    let packages = tempfile::tempdir().unwrap();
    let mut catalog = catalog_of(vec![GrammarSpec {
        queries: Some("none".into()),
        ..spec("json", &repo, &rev)
    }]);
    catalog.queries = Some(QuerySource {
        git: GitSource {
            url: repo.join("missing").display().to_string(),
            rev: rev.clone(),
            tag: None,
        },
        path: "runtime/queries".into(),
        files: vec!["folds.scm".into()],
    });
    assert!(install_grammar_pinned(&catalog, packages.path(), "json", None).is_err());
    assert!(!packages.path().join("json").exists());
}

#[test]
fn batch_install_deduplicates_deps_and_reuses_extra_queries() {
    let (tmp, repo, rev) = grammar_repo();
    let (qrepo, qrev) = query_repo(tmp.path());
    let packages = tempfile::tempdir().unwrap();
    let mk = |name: &str, inherits: Vec<String>| GrammarSpec {
        symbol: Some("json".into()),
        queries: Some("none".into()),
        inherits,
        ..spec(name, &repo, &rev)
    };
    let mut catalog = catalog_of(vec![
        mk("base", vec![]),
        mk("jsonx", vec!["base".into()]),
        mk("jsony", vec!["base".into()]),
    ]);
    catalog.queries = Some(QuerySource {
        git: GitSource {
            url: qrepo.display().to_string(),
            rev: qrev,
            tag: None,
        },
        path: "runtime/queries".into(),
        files: vec!["folds.scm".into()],
    });
    let order = catalog
        .grammar_install_order_many(&["base", "jsonx", "jsony", "base"])
        .unwrap();
    assert_eq!(
        order.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["base", "jsonx", "jsony"]
    );
    let staging = store::staging_dir(packages.path()).unwrap();
    let mut extra = ExtraQueries::new(catalog.query_source(), staging.path());
    let built = install_grammars_staged(
        &catalog,
        packages.path(),
        staging.path(),
        &order,
        None,
        &mut extra,
    )
    .unwrap();
    assert_eq!(built, ["base", "jsonx", "jsony"]);
    assert_eq!(extra.fetch_count(), 1);
}

#[test]
fn stale_cache_is_invalidated_when_catalog_rev_changes() {
    let (_tmp, repo, rev1) = grammar_repo();
    let packages = tempfile::tempdir().unwrap();
    let catalog_v1 = catalog_of(vec![spec("json", &repo, &rev1)]);
    install_grammars_pinned(&catalog_v1, packages.path(), &["json"], None).unwrap();
    assert!(grammar_is_current(&catalog_v1, packages.path(), "json"));

    std::fs::write(repo.join("README"), "v2").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "v2"]);
    let rev2 = git(&repo, &["rev-parse", "HEAD"]);
    let catalog_v2 = catalog_of(vec![spec("json", &repo, &rev2)]);
    assert!(!grammar_is_current(&catalog_v2, packages.path(), "json"));

    install_grammars_pinned(&catalog_v2, packages.path(), &["json"], None).unwrap();
    assert!(grammar_is_current(&catalog_v2, packages.path(), "json"));
    assert_eq!(
        read_manifest(&packages.path().join("json"))
            .unwrap()
            .rev
            .as_deref(),
        Some(rev2.as_str())
    );
}

/// Installs every built-in catalog grammar from GitHub and checks it compiles
/// and its queries load. Needs network and a C compiler, so it only runs on demand:
/// `cargo test -p ruvi-core --features treesitter -- --ignored builtin_catalog_installs`.
#[test]
#[ignore = "network: fetches every catalog grammar from GitHub"]
fn builtin_catalog_installs_from_network() {
    let catalog = Catalog::builtin();
    let packages = tempfile::tempdir().unwrap();
    for name in catalog.grammar_names() {
        install_grammar_pinned(&catalog, packages.path(), name, None)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let registry = GrammarRegistry::new(Some(packages.path().to_path_buf()));
    for name in catalog.grammar_names() {
        registry
            .load(name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}
