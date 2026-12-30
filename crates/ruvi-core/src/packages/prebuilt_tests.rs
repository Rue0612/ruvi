//! Installing grammars that come already compiled.

use super::super::lock::{LockedGrammar, Lockfile};
use super::super::servers::{current_platform, sha256_file};
use super::super::tests::{catalog_of, grammar_repo, spec};
use super::super::{Catalog, PackageError, install_grammar_pinned};
use super::{builtin, pack};
use crate::treesitter::{GrammarDownload, read_manifest};
use std::path::{Path, PathBuf};

/// A catalog whose JSON grammar has a compiled package. Its repository is
/// gone, so an install that compiles would fail.
struct World {
    tmp: tempfile::TempDir,
    catalog: Catalog,
    entry: LockedGrammar,
}

impl World {
    fn new() -> Self {
        let (tmp, repo, rev) = grammar_repo();
        let catalog = catalog_of(vec![spec("json", &repo, &rev)]);
        let built = tmp.path().join("built");
        install_grammar_pinned(&catalog, &built, "json", None).unwrap();
        let archive = tmp.path().join("json.tar.gz");
        pack(
            &built.join("json"),
            &[&repo.display().to_string()],
            &archive,
        )
        .unwrap();
        std::fs::remove_dir_all(&repo).unwrap();
        let entry = LockedGrammar {
            name: "json".into(),
            url: repo.display().to_string(),
            rev,
            queries_rev: None,
            download: [(current_platform(), download(&archive))].into(),
        };
        let catalog = catalog.with_prebuilt(vec![entry.clone()]);
        Self {
            tmp,
            catalog,
            entry,
        }
    }

    fn packages(&self) -> PathBuf {
        self.tmp.path().join("grammars")
    }
}

fn download(archive: &Path) -> GrammarDownload {
    GrammarDownload {
        url: format!("file://{}", archive.display()),
        sha256: sha256_file(archive).unwrap(),
    }
}

#[test]
fn a_compiled_grammar_installs_without_its_repository() {
    let world = World::new();
    install_grammar_pinned(&world.catalog, &world.packages(), "json", None).unwrap();
    let dir = world.packages().join("json");
    assert!(dir.join("queries/highlights.scm").is_file());
    assert!(dir.join("licenses/repo-LICENSE").is_file());
    assert!(!dir.join("src").exists());
    let manifest = read_manifest(&dir).unwrap();
    assert_eq!(manifest.rev.as_deref(), Some(world.entry.rev.as_str()));
    assert_eq!(manifest.file_types, ["json"]);
    assert_eq!(manifest.download, world.entry.download);
}

#[test]
fn a_lock_only_downloads_over_https() {
    let world = World::new();
    let mut entry = world.entry.clone();
    let here = entry.download.get_mut(&current_platform()).unwrap();
    here.url = "http://example.com/json.tar.gz".into();
    let lock = Lockfile {
        grammars: vec![entry],
        ..Lockfile::default()
    };
    let result = install_grammar_pinned(&world.catalog, &world.packages(), "json", Some(&lock));
    let err = result.unwrap_err().to_string();
    assert!(err.contains("url must be https://"), "{err}");
}

/// Compiling instead would hide that somebody changed the file.
#[test]
fn a_changed_archive_is_refused() {
    let world = World::new();
    std::fs::write(world.tmp.path().join("json.tar.gz"), "changed").unwrap();
    let err = install_grammar_pinned(&world.catalog, &world.packages(), "json", None).unwrap_err();
    assert!(err.to_string().contains("checksum mismatch"), "{err}");
    assert!(!world.packages().join("json").exists());
}

#[test]
fn an_archive_with_a_link_for_a_parser_is_refused() {
    let world = World::new();
    let package = world.tmp.path().join("linked");
    std::fs::create_dir_all(package.join("lib")).unwrap();
    std::fs::write(package.join("lib/other.so"), "").unwrap();
    std::os::unix::fs::symlink("other.so", package.join("lib/json.so")).unwrap();
    let archive = world.tmp.path().join("linked.tar.gz");
    for dir in ["licenses", "queries"] {
        std::fs::create_dir(package.join(dir)).unwrap();
    }
    std::fs::write(package.join("queries/highlights.scm"), "").unwrap();
    pack(&package, &[], &archive).unwrap();
    let mut entry = world.entry.clone();
    entry.download = [(current_platform(), download(&archive))].into();
    let catalog = world.catalog.clone().with_prebuilt(vec![entry]);
    let err = install_grammar_pinned(&catalog, &world.packages(), "json", None).unwrap_err();
    assert!(err.to_string().contains("it has no lib/json.so"), "{err}");
}

/// The lock brings the version of another machine, compiled too, after the
/// catalog moved on.
#[test]
fn the_lock_keeps_its_compiled_package() {
    let world = World::new();
    let catalog = world.catalog.clone().with_prebuilt(Vec::new());
    let lock = Lockfile {
        grammars: vec![world.entry.clone()],
        ..Lockfile::default()
    };
    install_grammar_pinned(&catalog, &world.packages(), "json", Some(&lock)).unwrap();
    assert!(world.packages().join("json/lib/json.so").is_file());
}

/// These need the repository, which is gone: the error is git's.
#[test]
fn anything_else_is_compiled() {
    let world = World::new();
    let compiles = |catalog: &Catalog, lock: Option<&Lockfile>| {
        let result = install_grammar_pinned(catalog, &world.packages(), "json", lock);
        assert!(
            matches!(result, Err(PackageError::Git { .. })),
            "{result:?}"
        );
    };
    let with = |change: &dyn Fn(&mut LockedGrammar)| {
        let mut entry = world.entry.clone();
        change(&mut entry);
        world.catalog.clone().with_prebuilt(vec![entry])
    };
    compiles(&with(&|e| e.rev = "0".repeat(40)), None);
    compiles(&with(&|e| e.queries_rev = Some("0".repeat(40))), None);
    compiles(&with(&|e| e.download.clear()), None);
    // The user's own entry replaces Ruvi's, and what was built from it.
    let mut own = world.catalog.clone();
    own.merge(world.catalog.clone().with_prebuilt(Vec::new()));
    compiles(&own, None);
    let lock = Lockfile {
        grammars: vec![LockedGrammar {
            rev: "0".repeat(40),
            download: std::collections::BTreeMap::new(),
            ..world.entry.clone()
        }],
        ..Lockfile::default()
    };
    compiles(&world.catalog, Some(&lock));
}

#[test]
fn the_same_package_packs_to_the_same_bytes() {
    let world = World::new();
    install_grammar_pinned(&world.catalog, &world.packages(), "json", None).unwrap();
    let again = world.tmp.path().join("again.tar.gz");
    pack(&world.packages().join("json"), &[&world.entry.url], &again).unwrap();
    let first = &world.entry.download[&current_platform()].sha256;
    assert_eq!(&sha256_file(&again).unwrap(), first);
}

#[test]
fn a_package_without_every_license_is_not_packed() {
    let world = World::new();
    install_grammar_pinned(&world.catalog, &world.packages(), "json", None).unwrap();
    let archive = world.tmp.path().join("unlicensed.tar.gz");
    let queries = "https://example.com/queries";
    let sources = [world.entry.url.as_str(), queries];
    let err = pack(&world.packages().join("json"), &sources, &archive).unwrap_err();
    assert_eq!(err, format!("{queries} has no license file"));
    assert!(!archive.exists());
}

/// As the `query` grammar was, with its queries in `queries/query/`.
#[test]
fn a_package_without_highlights_is_not_packed() {
    let world = World::new();
    install_grammar_pinned(&world.catalog, &world.packages(), "json", None).unwrap();
    let package = world.packages().join("json");
    let queries = package.join("queries");
    std::fs::create_dir(queries.join("json")).unwrap();
    let from = queries.join("highlights.scm");
    std::fs::rename(from, queries.join("json/highlights.scm")).unwrap();
    let archive = world.tmp.path().join("plain.tar.gz");
    let err = pack(&package, &[&world.entry.url], &archive).unwrap_err();
    assert_eq!(err, "the package has no queries/highlights.scm");
}

/// `builtin` falls back to an empty list, which would hide a broken file.
#[test]
fn the_built_in_list_is_valid() {
    let list: Lockfile = toml::from_str(include_str!("prebuilt.toml")).unwrap();
    assert_eq!(list.grammars, builtin());
    for grammar in &list.grammars {
        for (platform, file) in &grammar.download {
            assert!(
                file.url
                    .starts_with("https://github.com/Rue0612/ruvi-grammars/")
            );
            assert_eq!(file.sha256.len(), 64, "{} {platform}", grammar.name);
        }
    }
}
