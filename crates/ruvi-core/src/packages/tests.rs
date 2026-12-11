use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Catalog, GitSource, GrammarSpec, PackageError, install_grammar};
use crate::treesitter::{GrammarRegistry, read_manifest};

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
fn grammar_repo() -> (tempfile::TempDir, PathBuf, String) {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    copy_dir(&fixture(), &repo.join("grammars/json"));
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "grammar"]);
    let rev = git(&repo, &["rev-parse", "HEAD"]);
    (tmp, repo, rev)
}

fn spec(name: &str, repo: &Path, rev: &str) -> GrammarSpec {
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

fn catalog_of(specs: Vec<GrammarSpec>) -> Catalog {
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
    assert!(
        Catalog::from_toml("[[grammar]]\nname = \"../x\"\nurl = \"u\"\nrev = \"r\"\n").is_err()
    );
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

    let installed = install_grammar(&catalog, packages.path(), "json").unwrap();
    assert_eq!(installed, ["json"]);
    let dir = packages.path().join("json");
    assert_eq!(read_manifest(&dir).unwrap().file_types, ["json"]);
    assert!(dir.join("queries/highlights.scm").is_file());
    assert!(
        dir.join("lib").read_dir().unwrap().next().is_some(),
        "compiled at install time"
    );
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
    let installed = install_grammar(&catalog, packages.path(), "jsonx").unwrap();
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
        install_grammar(&short, packages.path(), "json"),
        Err(PackageError::Git { .. })
    ));

    let missing = catalog_of(vec![spec("json", &repo, &"0".repeat(40))]);
    assert!(install_grammar(&missing, packages.path(), "json").is_err());

    let escaping = GrammarSpec {
        path: Some("../../etc".into()),
        ..spec("json", &repo, &git(&repo, &["rev-parse", "HEAD"]))
    };
    assert!(matches!(
        install_grammar(&catalog_of(vec![escaping]), packages.path(), "json"),
        Err(PackageError::Install { .. })
    ));
    assert!(!packages.path().join("json").exists());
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
        install_grammar(&catalog, packages.path(), name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let registry = GrammarRegistry::new(Some(packages.path().to_path_buf()));
    for name in catalog.grammar_names() {
        registry.load(name).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}
