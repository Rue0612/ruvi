//! Plugins with a service (`:help plugin-service`) through the [`Manager`].

use std::path::PathBuf;

use super::super::super::lock::LockedPlugin;
use super::super::super::plugins::{
    InstalledBinary, MANIFEST_FILE, PLUGIN_FORMAT, PluginManifest, PluginSpec,
};
use super::super::super::servers::{ServerCatalog, current_platform};
use super::super::super::services::{self, InstalledService};
use super::super::super::{Catalog, store};
use super::super::{Dirs, Lockfile, Manager, Report, Wanted};
use super::*;

const PLUGIN: &str = "demo";
const URL: &str = "/nowhere/demo";

struct World {
    tmp: tempfile::TempDir,
    dirs: Dirs,
}

impl World {
    /// A data directory with release `version` of the plugin installed.
    fn installed(version: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let dirs = Dirs {
            grammars: data.join("grammars"),
            servers: data.join("servers"),
            plugins: data.join("plugins"),
            lock_file: tmp.path().join("packages.lock"),
            guard: data.join("packages.guard"),
        };
        let world = Self { tmp, dirs };
        world.install(version);
        world
    }

    fn install(&self, version: &str) {
        let platform = current_platform();
        let staged = self.tmp.path().join("staged");
        std::fs::create_dir_all(staged.join("source")).unwrap();
        let text = format!(
            "[plugin]\nname = \"{PLUGIN}\"\nversion = \"{version}\"\nprotocol = 1\n\
             [run]\ncommand = [\"bin/demo\"]\n[permissions]\nrequest = [\"service\"]\n\
             [service]\ncommand = [\"daemon\"]\nstop = [\"daemon\", \"stop\"]\nsocket = \"s\"\n\
             [service.files.daemon]\n{platform} = \"daemon-asset\"\n"
        );
        std::fs::write(staged.join("source/ruvi-plugin.toml"), text).unwrap();
        let binary = InstalledBinary {
            platform,
            asset: "daemon-asset".into(),
            sha256: "1".repeat(64),
        };
        let record = PluginManifest {
            format: PLUGIN_FORMAT,
            name: PLUGIN.into(),
            url: URL.into(),
            rev: "a".repeat(40),
            version: Some(version.into()),
            binary: None,
            service: Some(InstalledService {
                version: version.into(),
                tag: format!("v{version}"),
                files: [("daemon".to_owned(), binary)].into(),
            }),
        };
        let text = toml::to_string(&record).unwrap();
        std::fs::write(staged.join(MANIFEST_FILE), text).unwrap();
        std::fs::create_dir_all(self.dirs.plugins.clone()).unwrap();
        store::commit(&self.dirs.plugins, PLUGIN, &staged).unwrap();
        std::fs::create_dir_all(self.version_dir(version)).unwrap();
        std::fs::write(self.version_dir(version).join("daemon"), version).unwrap();
    }

    fn version_dir(&self, version: &str) -> PathBuf {
        services::service_dir(&self.dirs.plugins, PLUGIN).join(version)
    }

    fn with_manager<T>(&self, run: impl FnOnce(&Manager<'_>) -> T) -> T {
        let (grammars, servers) = (Catalog::default(), ServerCatalog::default());
        let manager = Manager::open(&self.dirs, &grammars, &servers, false).unwrap();
        run(&manager)
    }

    fn version(&self) -> Option<String> {
        self.with_manager(|m| m.installed_version(Kind::Plugin, PLUGIN))
    }
}

fn names() -> Vec<String> {
    vec![PLUGIN.to_owned()]
}

fn failure(report: &Report) -> String {
    match &report.changes[0].outcome {
        Outcome::Failed(err) => err.to_string(),
        other => panic!("expected a failure, got {other:?}"),
    }
}

/// The lock pins every file of the service, and a refresh keeps the hashes
/// that other machines recorded.
#[test]
fn the_lock_pins_the_files_of_the_service() {
    let world = World::installed("1.0.0");
    let mut old = Lockfile::default();
    let mut plugin = LockedPlugin {
        name: PLUGIN.into(),
        url: URL.into(),
        version: Some("1.0.0".into()),
        rev: "a".repeat(40),
        ..LockedPlugin::default()
    };
    let other = [("riscv64-plan9".to_owned(), "2".repeat(64))];
    plugin.service.insert("daemon".into(), other.into());
    old.plugins.push(plugin);
    let refresh = |old: &Lockfile| {
        let dirs = &world.dirs;
        old.refreshed(&dirs.grammars, &dirs.servers, &dirs.plugins, &[])
    };
    let lock = refresh(&old);
    lock.write(&world.dirs.lock_file).unwrap();
    let lock = Lockfile::read(&world.dirs.lock_file).unwrap();
    let hashes = &lock.plugin(PLUGIN).unwrap().service["daemon"];
    assert_eq!(hashes[&current_platform()], "1".repeat(64));
    assert_eq!(hashes["riscv64-plan9"], "2".repeat(64));

    old.plugins[0].rev = "b".repeat(40);
    let moved = refresh(&old);
    assert_eq!(moved.plugin(PLUGIN).unwrap().service["daemon"].len(), 1);
}

#[test]
fn removing_a_plugin_deletes_its_service() {
    let world = World::installed("1.0.0");
    world.install("1.1.0");
    let report = world.with_manager(|m| m.remove(Kind::Plugin, &names()).unwrap());
    assert_eq!(report.changes[0].outcome, Outcome::Removed);
    assert!(!services::service_dir(&world.dirs.plugins, PLUGIN).exists());
    assert_eq!(world.version(), None);
}

/// The files are gone, and can't be downloaded: the plugin doesn't come back
/// without them.
#[test]
fn a_rollback_that_cannot_get_the_service_changes_nothing() {
    let world = World::installed("1.0.0");
    world.with_manager(|m| m.remove(Kind::Plugin, &names()).unwrap());
    let report = world.with_manager(|m| m.rollback(Kind::Plugin, &names()).unwrap());
    let err = failure(&report);
    assert!(err.contains("not a github.com repository"), "{err}");
    assert_eq!(world.version(), None);
    assert!(store::has_previous(&world.dirs.plugins, PLUGIN));
}

#[test]
fn a_rollback_with_the_files_in_place_needs_no_download() {
    let world = World::installed("1.0.0");
    world.install("1.1.0");
    let report = world.with_manager(|m| m.rollback(Kind::Plugin, &names()).unwrap());
    assert!(!report.failed(), "{:?}", report.changes);
    assert_eq!(world.version().as_deref(), Some("1.0.0"));
}

/// A sync notices a file that somebody deleted, and says when it can't put
/// it back.
#[test]
fn a_sync_checks_that_the_files_are_there() {
    let world = World::installed("1.0.0");
    let wanted = Wanted {
        plugins: vec![PluginSpec {
            name: PLUGIN.into(),
            url: URL.into(),
            version: Some("1".into()),
            ..PluginSpec::default()
        }],
        ..Wanted::default()
    };
    let sync = || world.with_manager(|m| m.sync(&wanted).unwrap());
    let current = Outcome::UpToDate("1.0.0".into());
    assert_eq!(sync().changes[0].outcome, current);
    std::fs::remove_file(world.version_dir("1.0.0").join("daemon")).unwrap();
    assert!(failure(&sync()).contains("not a github.com repository"));
}

#[test]
fn pruning_goes_through_the_manager() {
    let world = World::installed("1.0.0");
    world.install("1.1.0");
    world.install("1.2.0");
    world.with_manager(|m| m.prune_services(PLUGIN, &[]).unwrap());
    let left = ["1.0.0", "1.1.0", "1.2.0"].map(|v| world.version_dir(v).exists());
    assert_eq!(left, [false, true, true]);
}
