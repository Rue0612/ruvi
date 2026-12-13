use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

use super::*;
use crate::packages::lock::Lockfile;
use crate::packages::{GitSource, GrammarSpec};

const PLATFORM: &str = "x86_64-testos";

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

/// Everything one test needs: a git repo with the JSON grammar (two
/// commits), a fake server download, catalogs and package directories.
struct World {
    tmp: tempfile::TempDir,
    repo: PathBuf,
    rev1: String,
    rev2: String,
    dirs: Dirs,
}

impl World {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        copy_dir(&fixture(), &repo.join("grammars/json"));
        git(&repo, &["init", "--quiet"]);
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "--quiet", "-m", "one"]);
        let rev1 = git(&repo, &["rev-parse", "HEAD"]);
        std::fs::write(repo.join("README"), "two").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "--quiet", "-m", "two"]);
        let rev2 = git(&repo, &["rev-parse", "HEAD"]);
        let dirs = Self::dirs_in(tmp.path());
        Self {
            tmp,
            repo,
            rev1,
            rev2,
            dirs,
        }
    }

    fn dirs_in(root: &Path) -> Dirs {
        Dirs {
            grammars: root.join("data/grammars"),
            servers: root.join("data/servers"),
            plugins: root.join("data/plugins"),
            lock_file: root.join("config/packages.lock"),
            guard: root.join("data/packages.guard"),
        }
    }

    fn grammars(&self, rev: &str) -> Catalog {
        let spec = GrammarSpec {
            name: "json".into(),
            git: GitSource {
                url: self.repo.display().to_string(),
                rev: rev.into(),
                tag: None,
            },
            path: Some("grammars/json".into()),
            file_types: vec!["json".into()],
            ..GrammarSpec::default()
        };
        let mut catalog = Catalog::default();
        catalog.grammars.insert(spec.name.clone(), spec);
        catalog
    }

    /// A server catalog whose `fake` download holds `content`, at `version`.
    fn servers(&self, version: &str, content: &str) -> ServerCatalog {
        let file = self.tmp.path().join(format!("fake-ls-{version}"));
        std::fs::write(&file, content).unwrap();
        let sha: String = Sha256::digest(content.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        ServerCatalog::from_toml(&format!(
            r#"
[[server]]
name = "fake"
command = ["fake-ls"]
version = "{version}"
[server.download.{PLATFORM}]
url = "file://{}"
sha256 = "{sha}"
archive = "binary"
bin = "fake-ls"
"#,
            file.display()
        ))
        .unwrap()
    }

    fn lock(&self) -> Lockfile {
        Lockfile::read(&self.dirs.lock_file).unwrap()
    }
}

fn open<'a>(dirs: &'a Dirs, g: &'a Catalog, s: &'a ServerCatalog) -> Manager<'a> {
    Manager::open_for(dirs, g, s, false, PLATFORM.to_owned()).unwrap()
}

fn wanted() -> Wanted {
    Wanted {
        grammars: vec!["json".into()],
        servers: vec!["fake".into()],
        ..Wanted::default()
    }
}

fn outcomes(report: &Report) -> Vec<String> {
    report.changes.iter().map(ToString::to_string).collect()
}

#[test]
fn sync_installs_what_config_wants_and_locks_exact_versions() {
    let w = World::new();
    let (g, s) = (w.grammars(&w.rev1), w.servers("1.0", "v1"));
    let m = open(&w.dirs, &g, &s);
    let report = m.sync(&wanted()).unwrap();
    assert!(!report.failed(), "{:?}", outcomes(&report));
    assert!(report.changed(Kind::Grammar) && report.changed(Kind::Server));

    let lock = w.lock();
    assert_eq!(lock.grammar("json").unwrap().rev, w.rev1);
    let server = lock.server("fake").unwrap();
    assert_eq!(server.version, "1.0");
    assert_eq!(server.download[PLATFORM].bin, "fake-ls");

    // Nothing to do the second time: syncing is cheap and idempotent.
    assert_eq!(m.sync(&wanted()).unwrap(), Report::default());
}

#[test]
fn the_lockfile_reproduces_versions_until_update_and_rollback_undoes_it() {
    let w = World::new();
    {
        let (g, s) = (w.grammars(&w.rev1), w.servers("1.0", "v1"));
        open(&w.dirs, &g, &s).sync(&wanted()).unwrap();
    }
    // A newer Ruvi pins newer versions in its catalog.
    let (g2, s2) = (w.grammars(&w.rev2), w.servers("2.0", "v2"));

    // A fresh machine with the same lockfile gets the locked versions.
    let other = World::dirs_in(&w.tmp.path().join("other"));
    std::fs::create_dir_all(other.lock_file.parent().unwrap()).unwrap();
    std::fs::copy(&w.dirs.lock_file, &other.lock_file).unwrap();
    let report = open(&other, &g2, &s2).sync(&Wanted::default()).unwrap();
    assert!(!report.failed(), "{:?}", outcomes(&report));
    let installed = crate::treesitter::read_manifest(&other.grammars.join("json")).unwrap();
    assert_eq!(installed.rev.as_deref(), Some(w.rev1.as_str()));
    assert_eq!(
        std::fs::read_to_string(other.servers.join("fake/fake-ls")).unwrap(),
        "v1"
    );

    // Update moves to the catalog's pins and rewrites the lock.
    let m = open(&w.dirs, &g2, &s2);
    let report = m.update(Kind::Grammar, &["all".into()]).unwrap();
    assert!(!report.failed(), "{:?}", outcomes(&report));
    let report = m.update(Kind::Server, &["fake".into()]).unwrap();
    assert_eq!(outcomes(&report), ["updated server fake 1.0 -> 2.0"]);
    assert_eq!(w.lock().grammar("json").unwrap().rev, w.rev2);
    assert_eq!(w.lock().server("fake").unwrap().version, "2.0");
    let report = m.update(Kind::Server, &["fake".into()]).unwrap();
    assert_eq!(outcomes(&report), ["server fake 2.0 is up to date"]);

    // Rollback swaps the previous versions back, lock included.
    m.rollback(Kind::Grammar, &["json".into()]).unwrap();
    let report = m.rollback(Kind::Server, &["fake".into()]).unwrap();
    assert_eq!(outcomes(&report), ["rolled back server fake to 1.0"]);
    assert_eq!(w.lock().grammar("json").unwrap().rev, w.rev1);
    assert_eq!(w.lock().server("fake").unwrap().version, "1.0");
    assert_eq!(
        std::fs::read_to_string(w.dirs.servers.join("fake/fake-ls")).unwrap(),
        "v1"
    );
}

#[test]
fn removal_drops_the_lock_entry_and_can_be_rolled_back() {
    let w = World::new();
    let (g, s) = (w.grammars(&w.rev1), w.servers("1.0", "v1"));
    let m = open(&w.dirs, &g, &s);
    m.sync(&wanted()).unwrap();

    let report = m
        .remove(Kind::Server, &["fake".into(), "nope".into()])
        .unwrap();
    assert_eq!(
        outcomes(&report),
        [
            "removed server fake (undo with --rollback-server fake)",
            "server nope: `nope` is not installed"
        ]
    );
    assert!(w.lock().server("fake").is_none());
    m.remove(Kind::Grammar, &["json".into()]).unwrap();
    assert!(w.lock().grammar("json").is_none());
    assert_eq!(m.installed(Kind::Grammar), [] as [&str; 0]);

    m.rollback(Kind::Server, &["fake".into()]).unwrap();
    m.rollback(Kind::Grammar, &["json".into()]).unwrap();
    assert_eq!(w.lock().server("fake").unwrap().version, "1.0");
    assert_eq!(w.lock().grammar("json").unwrap().rev, w.rev1);
    assert_eq!(m.installed(Kind::Grammar), ["json"]);
    let report = m.rollback(Kind::Server, &["ghost".into()]).unwrap();
    assert_eq!(
        outcomes(&report),
        ["server ghost: `ghost` has no previous version to roll back to"]
    );
}

#[test]
fn a_failed_install_leaves_the_installed_version_and_lock_alone() {
    let w = World::new();
    {
        let (g, s) = (w.grammars(&w.rev1), w.servers("1.0", "v1"));
        open(&w.dirs, &g, &s).sync(&wanted()).unwrap();
    }
    let lock_before = w.lock();

    // The server download no longer matches its checksum; the grammar's
    // pinned commit does not exist.
    let s2 = w.servers("2.0", "v2");
    std::fs::write(w.tmp.path().join("fake-ls-2.0"), "tampered").unwrap();
    let g2 = w.grammars(&"0".repeat(40));
    let m = open(&w.dirs, &g2, &s2);
    let report = m.update(Kind::Server, &["fake".into()]).unwrap();
    assert!(report.failed());
    assert!(
        outcomes(&report)[0].contains("checksum mismatch"),
        "{:?}",
        outcomes(&report)
    );
    let report = m.update(Kind::Grammar, &["json".into()]).unwrap();
    assert!(report.failed());

    assert_eq!(w.lock(), lock_before);
    assert_eq!(
        std::fs::read_to_string(w.dirs.servers.join("fake/fake-ls")).unwrap(),
        "v1"
    );
    let installed = crate::treesitter::read_manifest(&w.dirs.grammars.join("json")).unwrap();
    assert_eq!(installed.rev.as_deref(), Some(w.rev1.as_str()));
    // No staging leftovers.
    for root in [&w.dirs.grammars, &w.dirs.servers] {
        for entry in std::fs::read_dir(root).unwrap() {
            let name = entry.unwrap().file_name();
            let name = name.to_string_lossy();
            assert!(!name.starts_with(".staging"), "{name} left behind");
        }
    }
}

#[test]
fn servers_found_elsewhere_are_not_installed_and_one_manager_at_a_time() {
    let w = World::new();
    let bin = w.tmp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("fake-ls"), "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(bin.join("fake-ls"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    let (g, s) = (Catalog::default(), w.servers("1.0", "v1"));
    let m = open(&w.dirs, &g, &s);
    let wanted = Wanted {
        servers: vec!["fake".into()],
        extra_paths: vec![bin.clone()],
        ..Wanted::default()
    };
    let report = m.sync(&wanted).unwrap();
    assert_eq!(
        outcomes(&report),
        [format!(
            "server fake found at {}",
            bin.join("fake-ls").display()
        )]
    );
    assert!(!w.dirs.lock_file.exists(), "no lockfile for nothing");

    let busy = Manager::open_for(&w.dirs, &g, &s, false, PLATFORM.to_owned()).unwrap_err();
    assert_eq!(busy, PackageError::Busy);
    drop(m);
    assert!(Manager::open_for(&w.dirs, &g, &s, false, PLATFORM.to_owned()).is_ok());
}

fn plugin(w: &World, rev: &str) -> plugins::PluginSpec {
    plugins::PluginSpec {
        name: "harness".into(),
        url: w.repo.display().to_string(),
        version: None,
        rev: Some(rev.into()),
        ..Default::default()
    }
}

fn release(w: &World, req: &str) -> plugins::PluginSpec {
    plugins::PluginSpec {
        name: "harness".into(),
        url: w.repo.display().to_string(),
        version: Some(req.into()),
        rev: None,
        ..Default::default()
    }
}

fn plugin_wanted(w: &World, rev: &str) -> Wanted {
    Wanted {
        plugins: vec![plugin(w, rev)],
        ..Wanted::default()
    }
}

#[test]
fn plugins_install_lock_update_remove_and_roll_back_like_other_packages() {
    let w = World::new();
    let (g, s) = (w.grammars(&w.rev1), w.servers("1.0", "v1"));
    let m = open(&w.dirs, &g, &s);

    let report = m.sync(&plugin_wanted(&w, &w.rev1)).unwrap();
    assert!(!report.failed(), "{:?}", outcomes(&report));
    assert!(report.changed(Kind::Plugin));
    assert_eq!(w.lock().plugin("harness").unwrap().rev, w.rev1);
    assert_eq!(m.installed(Kind::Plugin), ["harness"]);
    assert_eq!(
        m.sync(&plugin_wanted(&w, &w.rev1)).unwrap().changes.len(),
        1
    );
    assert!(
        !m.sync(&plugin_wanted(&w, &w.rev1))
            .unwrap()
            .changed(Kind::Plugin)
    );

    // Changing `rev` in config.toml moves the plugin on the next sync.
    let report = m.sync(&plugin_wanted(&w, &w.rev2)).unwrap();
    assert!(
        matches!(report.changes[0].outcome, Outcome::Updated { .. }),
        "{:?}",
        outcomes(&report)
    );
    assert_eq!(w.lock().plugin("harness").unwrap().rev, w.rev2);

    let report = m.rollback(Kind::Plugin, &["harness".into()]).unwrap();
    assert!(!report.failed(), "{:?}", outcomes(&report));
    assert_eq!(w.lock().plugin("harness").unwrap().rev, w.rev1);

    let report = m.remove(Kind::Plugin, &["harness".into()]).unwrap();
    assert_eq!(report.changes[0].outcome, Outcome::Removed);
    assert!(w.lock().plugin("harness").is_none());
    m.rollback(Kind::Plugin, &["harness".into()]).unwrap();
    assert_eq!(w.lock().plugin("harness").unwrap().rev, w.rev1);
}

#[test]
fn a_fresh_machine_installs_plugins_from_the_lockfile_alone() {
    let w = World::new();
    let (g, s) = (w.grammars(&w.rev1), w.servers("1.0", "v1"));
    open(&w.dirs, &g, &s)
        .sync(&plugin_wanted(&w, &w.rev1))
        .unwrap();
    let other = World::dirs_in(&w.tmp.path().join("other"));
    std::fs::create_dir_all(other.lock_file.parent().unwrap()).unwrap();
    std::fs::copy(&w.dirs.lock_file, &other.lock_file).unwrap();
    let report = open(&other, &g, &s).sync(&Wanted::default()).unwrap();
    assert!(!report.failed(), "{:?}", outcomes(&report));
    let m = plugins::read_manifest(&other.plugins, "harness").unwrap();
    assert_eq!(m.rev, w.rev1);
}

#[test]
fn install_and_update_use_the_config_entries_and_bad_entries_fail_clearly() {
    let w = World::new();
    let (g, s) = (w.grammars(&w.rev1), w.servers("1.0", "v1"));
    {
        let m = open(&w.dirs, &g, &s).with_plugins(vec![plugin(&w, &w.rev1)]);
        let report = m.install(Kind::Plugin, &["harness".into()]).unwrap();
        assert!(!report.failed(), "{:?}", outcomes(&report));
    }

    let m = open(&w.dirs, &g, &s).with_plugins(vec![plugin(&w, &w.rev2)]);
    let report = m.update(Kind::Plugin, &["all".into()]).unwrap();
    assert!(matches!(report.changes[0].outcome, Outcome::Updated { .. }));

    let report = m.install(Kind::Plugin, &["nope".into()]).unwrap();
    assert!(report.failed());
    drop(m);

    let mut bad = plugin(&w, "main");
    bad.name = "bad".into();
    let report = open(&w.dirs, &g, &s)
        .sync(&Wanted {
            plugins: vec![bad],
            ..Wanted::default()
        })
        .unwrap();
    assert!(report.failed());
    assert!(
        outcomes(&report)[0].contains("40-character"),
        "{:?}",
        outcomes(&report)
    );
    assert!(!w.dirs.plugins.join("bad").exists());
}

#[test]
fn releases_resolve_like_cargo_sync_never_upgrades_and_moved_tags_are_refused() {
    let w = World::new();
    let (g, s) = (w.grammars(&w.rev1), w.servers("1.0", "v1"));
    git(&w.repo, &["tag", "v1.0.0", &w.rev1]);
    let wanted = |req: &str| Wanted {
        plugins: vec![release(&w, req)],
        ..Wanted::default()
    };

    let m = open(&w.dirs, &g, &s);
    let report = m.sync(&wanted("1.0")).unwrap();
    assert!(!report.failed(), "{:?}", outcomes(&report));
    assert_eq!(outcomes(&report), ["installed plugin harness 1.0.0"]);
    let locked = w.lock().plugin("harness").unwrap().clone();
    assert_eq!(
        (locked.version.as_deref(), locked.rev.as_str()),
        (Some("1.0.0"), w.rev1.as_str())
    );

    // A newer release appears. Sync keeps the locked one.
    git(&w.repo, &["tag", "v1.1.0", &w.rev2]);
    let report = m.sync(&wanted("1.0")).unwrap();
    assert_eq!(outcomes(&report), ["plugin harness 1.0.0 is up to date"]);

    // A fresh machine with the same lockfile also gets 1.0.0.
    let other = World::dirs_in(&w.tmp.path().join("other"));
    std::fs::create_dir_all(other.lock_file.parent().unwrap()).unwrap();
    std::fs::copy(&w.dirs.lock_file, &other.lock_file).unwrap();
    drop(m);
    {
        let m2 = open(&other, &g, &s);
        let report = m2.sync(&wanted("1.0")).unwrap();
        assert_eq!(outcomes(&report), ["installed plugin harness 1.0.0"]);
        assert_eq!(
            plugins::read_manifest(&other.plugins, "harness")
                .unwrap()
                .rev,
            w.rev1
        );
    }

    // Update moves to the newest matching release; a requirement that
    // excludes it does not.
    let m = open(&w.dirs, &g, &s).with_plugins(vec![release(&w, "1.0")]);
    let report = m.update(Kind::Plugin, &["all".into()]).unwrap();
    assert_eq!(outcomes(&report), ["updated plugin harness 1.0.0 -> 1.1.0"]);
    assert_eq!(w.lock().plugin("harness").unwrap().rev, w.rev2);
    let report = m.update(Kind::Plugin, &["all".into()]).unwrap();
    assert_eq!(outcomes(&report), ["plugin harness 1.1.0 is up to date"]);
    drop(m);

    // The 1.0.0 tag is moved to another commit. A machine installing from
    // the old lockfile refuses it.
    git(&w.repo, &["tag", "-f", "v1.0.0", &w.rev2]);
    let third = World::dirs_in(&w.tmp.path().join("third"));
    std::fs::create_dir_all(third.lock_file.parent().unwrap()).unwrap();
    std::fs::copy(&other.lock_file, &third.lock_file).unwrap();
    let report = open(&third, &g, &s).sync(&wanted("=1.0.0")).unwrap();
    assert!(report.failed());
    let text = outcomes(&report).join("\n");
    assert!(
        text.contains("was moved") && text.contains("Refusing"),
        "{text}"
    );
    assert!(!third.plugins.join("harness").exists());

    // No release matches.
    let report = open(&w.dirs, &g, &s).sync(&wanted("9")).unwrap();
    assert!(
        outcomes(&report)[0].contains("no release matches"),
        "{:?}",
        outcomes(&report)
    );
}

#[test]
fn dropping_a_manager_releases_the_lock_even_if_the_descriptor_was_copied() {
    // A child forked by another thread briefly holds a copy of every open
    // descriptor. Closing ours must not be what releases the lock.
    let w = World::new();
    let (g, s) = (Catalog::default(), ServerCatalog::default());
    let m = open(&w.dirs, &g, &s);
    let copy = m.guard.try_clone().unwrap();
    drop(m);
    assert!(Manager::open_for(&w.dirs, &g, &s, false, PLATFORM.to_owned()).is_ok());
    drop(copy);
}
