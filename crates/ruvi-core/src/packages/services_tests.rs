//! A plugin's service (`:help plugin-service`). Releases are served from a local
//! directory through `file://`, so these tests need `git` but no network.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::lock::LockedPlugin;
use super::super::plugins::{
    PluginManifest, PluginSpec, Resolved, install_plugin_from, read_manifest,
};
use super::super::servers::{current_platform, sha256_file};
use super::*;

pub(super) const PLUGIN: &str = "demo";
const FILES: [&str; 2] = ["demo-daemon", "demo-helper"];

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

pub(super) fn manifest() -> String {
    let platform = current_platform();
    format!(
        "[plugin]\nname = \"{PLUGIN}\"\nversion = \"1.0.0\"\nprotocol = 1\n\n\
         [run]\ncommand = [\"bin/demo\"]\n\n\
         [permissions]\nrequest = [\"service\"]\n\n\
         [service]\ncommand = [\"demo-daemon\", \"run\"]\n\
         stop = [\"demo-daemon\", \"stop\"]\nsocket = \"daemon.sock\"\n\n\
         [service.files.demo-daemon]\n{platform} = \"demo-daemon-asset\"\n\n\
         [service.files.demo-helper]\n{platform} = \"demo-helper-asset\"\n"
    )
}

/// A plugin repository and the release its files come from.
struct World {
    tmp: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let world = Self {
            tmp: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(world.repo()).unwrap();
        std::fs::create_dir_all(world.release()).unwrap();
        git(&world.repo(), &["init", "--quiet"]);
        world
    }

    fn repo(&self) -> PathBuf {
        self.tmp.path().join("repo")
    }

    fn release(&self) -> PathBuf {
        self.tmp.path().join("release")
    }

    fn base(&self) -> String {
        format!("file://{}", self.release().display())
    }

    fn plugins(&self) -> PathBuf {
        self.tmp.path().join("data/plugins")
    }

    /// Commits `manifest` as release `version`, whose files hold `content`.
    fn publish(&self, version: &str, content: &str) -> Resolved {
        self.commit(&manifest(), version);
        self.write_assets(content);
        Resolved {
            version: Some(version.to_owned()),
            rev: git(&self.repo(), &["rev-parse", "HEAD"]),
            tag: Some(format!("v{version}")),
        }
    }

    /// The release's files, and the list with their hashes.
    fn write_assets(&self, content: &str) {
        let sums: String = FILES
            .iter()
            .map(|file| {
                let asset = self.release().join(format!("{file}-asset"));
                std::fs::write(&asset, format!("{file} {content}")).unwrap();
                format!("{}  {file}-asset\n", sha256_file(&asset).unwrap())
            })
            .collect();
        std::fs::write(self.release().join("SHA256SUMS"), sums).unwrap();
    }

    fn commit(&self, manifest: &str, version: &str) {
        std::fs::write(self.repo().join("ruvi-plugin.toml"), manifest).unwrap();
        std::fs::write(self.repo().join("VERSION"), version).unwrap();
        git(&self.repo(), &["add", "."]);
        git(&self.repo(), &["commit", "--quiet", "-m", version]);
    }

    fn spec(&self) -> PluginSpec {
        PluginSpec {
            name: PLUGIN.into(),
            url: self.repo().display().to_string(),
            version: Some("1".into()),
            ..PluginSpec::default()
        }
    }

    fn install(
        &self,
        release: &Resolved,
        locked: Option<&LockedPlugin>,
    ) -> Result<PluginManifest, PackageError> {
        let base = self.base();
        install_plugin_from(&self.plugins(), &self.spec(), release, locked, Some(&base))
    }

    fn locked(&self, release: &Resolved, file: &str, sha: &str) -> LockedPlugin {
        LockedPlugin {
            name: PLUGIN.into(),
            url: self.spec().url,
            version: release.version.clone(),
            rev: release.rev.clone(),
            service: [(
                file.to_owned(),
                [(current_platform(), sha.to_owned())].into(),
            )]
            .into(),
            ..LockedPlugin::default()
        }
    }

    fn service(&self) -> Result<Option<Service>, PackageError> {
        installed(&self.plugins(), PLUGIN)
    }

    /// Names in the plugin's service directory, sorted.
    fn listing(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(service_dir(&self.plugins(), PLUGIN)) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

#[test]
fn a_release_installs_every_file_in_a_directory_of_its_version() {
    let world = World::new();
    let release = world.publish("1.0.0", "one");
    let record = world.install(&release, None).unwrap().service.unwrap();
    assert_eq!(record.version, format!("1.0.0-{}", &release.rev[..12]));
    assert_eq!(world.listing(), std::slice::from_ref(&record.version));

    let service = world.service().unwrap().unwrap();
    let dir = service_dir(&world.plugins(), PLUGIN).join(&record.version);
    assert_eq!(service.version, record.version);
    assert_eq!(service.url, world.spec().url);
    assert_eq!(service.socket, "daemon.sock");
    assert_eq!(service.command.program, dir.join("demo-daemon"));
    assert_eq!(service.command.args, ["run"]);
    assert_eq!(service.stop.program, dir.join("demo-daemon"));
    assert_eq!(service.stop.args, ["stop"]);
    for file in FILES {
        assert_eq!(
            std::fs::read_to_string(dir.join(file)).unwrap(),
            format!("{file} one")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = dir.join(file).metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "{file} must be runnable");
            assert_eq!(mode & 0o022, 0, "only the user may change {file}");
        }
    }
}

/// A wrong hash, no hash or no file fails the whole install: the old version
/// stays, and nothing of the new one does.
#[test]
fn a_release_with_a_bad_file_installs_nothing() {
    let world = World::new();
    let first = world.publish("1.0.0", "one");
    world.install(&first, None).unwrap();
    let before = (world.listing(), world.service().unwrap());
    let refused = |release: &Resolved, locked: Option<&LockedPlugin>, why: &str| {
        let err = world.install(release, locked).unwrap_err().to_string();
        assert!(err.contains(why) && err.contains("demo-helper"), "{err}");
        assert_eq!((world.listing(), world.service().unwrap()), before);
        let manifest = read_manifest(&world.plugins(), PLUGIN).unwrap();
        assert_eq!(manifest.rev, first.rev);
    };
    let sums = world.release().join("SHA256SUMS");
    let helper = world.release().join("demo-helper-asset");

    let second = world.publish("1.1.0", "two");
    std::fs::write(&helper, "tampered").unwrap();
    refused(&second, None, "checksum mismatch");

    world.write_assets("two");
    let listed = std::fs::read_to_string(&sums).unwrap();
    std::fs::write(&sums, listed.lines().next().unwrap()).unwrap();
    refused(&second, None, "no checksum");

    let locked = world.locked(&second, "demo-helper", &"0".repeat(64));
    refused(&second, Some(&locked), "changed since it was locked");

    std::fs::write(&sums, &listed).unwrap();
    std::fs::remove_file(&helper).unwrap();
    refused(&second, None, "demo-helper-asset");
}

#[test]
fn a_file_without_a_build_for_this_platform_fails_the_install() {
    let world = World::new();
    let mut release = world.publish("1.0.0", "one");
    let here = format!("{} = \"demo-helper-asset\"", current_platform());
    let text = manifest().replace(&here, "riscv64-plan9 = \"demo-helper-asset\"");
    world.commit(&text, "other");
    release.rev = git(&world.repo(), &["rev-parse", "HEAD"]);
    let err = world.install(&release, None).unwrap_err().to_string();
    assert!(err.contains("no build for"), "{err}");
    assert!(err.contains("demo-helper"), "{err}");
    assert!(read_manifest(&world.plugins(), PLUGIN).is_none());
    assert_eq!(world.listing(), [""; 0]);
}

#[test]
fn a_service_outside_github_releases_is_not_installable() {
    let world = World::new();
    let release = world.publish("1.0.0", "one");
    let err = install_plugin_from(&world.plugins(), &world.spec(), &release, None, None);
    let err = err.unwrap_err().to_string();
    assert!(err.contains("not a github.com repository"), "{err}");
    assert_eq!(world.listing(), [""; 0]);
}

/// The files were in place when the install died, before the plugin was: the
/// next one uses them, and clears what the dead one was downloading.
#[test]
fn an_interrupted_install_is_finished_by_the_next_one() {
    let world = World::new();
    let release = world.publish("1.0.0", "one");
    world.install(&release, None).unwrap();
    std::fs::remove_dir_all(world.plugins()).unwrap();
    let dir = service_dir(&world.plugins(), PLUGIN);
    std::fs::create_dir_all(dir.join(".staging-dead/files")).unwrap();

    let record = world.install(&release, None).unwrap().service.unwrap();
    assert_eq!(world.listing(), [record.version]);
    assert!(world.service().unwrap().is_some());
}

/// A version may be running, so its files are never replaced: not even when
/// the same commit now publishes others.
#[test]
fn files_of_an_installed_version_are_never_replaced() {
    let world = World::new();
    let release = world.publish("1.0.0", "one");
    let record = world.install(&release, None).unwrap().service.unwrap();
    let daemon = service_dir(&world.plugins(), PLUGIN)
        .join(&record.version)
        .join("demo-daemon");
    world.write_assets("other");

    let err = world.install(&release, None).unwrap_err().to_string();
    assert!(err.contains("other content"), "{err}");
    assert_eq!(std::fs::read_to_string(daemon).unwrap(), "demo-daemon one");
}

/// Only what is missing comes back, with the hash it was installed with.
#[test]
fn a_missing_file_is_put_back_and_the_others_stay() {
    let world = World::new();
    let release = world.publish("1.0.0", "one");
    let record = world.install(&release, None).unwrap().service.unwrap();
    let package = world.plugins().join(PLUGIN);
    assert!(!is_incomplete(&world.plugins(), &package, PLUGIN));
    let dir = service_dir(&world.plugins(), PLUGIN).join(&record.version);
    std::fs::remove_file(dir.join("demo-helper")).unwrap();
    assert!(is_incomplete(&world.plugins(), &package, PLUGIN));
    let err = world.service().unwrap_err().to_string();
    assert!(
        err.contains("demo-helper") && err.contains("--sync"),
        "{err}"
    );

    let daemon = std::fs::File::open(dir.join("demo-daemon")).unwrap();
    let asset = world.release().join("demo-helper-asset");
    std::fs::write(&asset, "tampered").unwrap();
    let base = world.base();
    let restore = || restore_from(&world.plugins(), &package, PLUGIN, Some(&base));
    assert!(restore().unwrap_err().to_string().contains("checksum"));
    assert!(!dir.join("demo-helper").exists());

    std::fs::write(&asset, "demo-helper one").unwrap();
    restore().unwrap();
    assert!(world.service().unwrap().is_some());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let now = dir.join("demo-daemon").metadata().unwrap();
        assert_eq!(now.ino(), daemon.metadata().unwrap().ino());
    }
}

#[cfg(unix)]
#[test]
fn links_are_never_run_or_followed() {
    use std::os::unix::fs::symlink;
    let world = World::new();
    let release = world.publish("1.0.0", "one");
    let record = world.install(&release, None).unwrap().service.unwrap();
    let root = service_dir(&world.plugins(), PLUGIN);
    let dir = root.join(&record.version);
    let outside = world.tmp.path().join("outside");

    std::fs::rename(&dir, &outside).unwrap();
    symlink(&outside, &dir).unwrap();
    let err = world.service().unwrap_err().to_string();
    assert!(err.contains("link"), "{err}");
    let err = world.install(&release, None).unwrap_err().to_string();
    assert!(err.contains("link"), "{err}");

    std::fs::remove_file(&dir).unwrap();
    std::fs::rename(&outside, &dir).unwrap();
    std::fs::remove_file(dir.join("demo-daemon")).unwrap();
    symlink("/bin/sh", dir.join("demo-daemon")).unwrap();
    let err = world.service().unwrap_err().to_string();
    assert!(err.contains("demo-daemon"), "{err}");
    assert!(world.install(&release, None).is_err());
}

/// The files the developer built are beside the plugin's own program, and
/// nothing is downloaded.
#[test]
fn a_rev_pin_uses_the_files_built_in_the_source() {
    let world = World::new();
    let release = world.publish("1.0.0", "one");
    let spec = PluginSpec {
        version: None,
        rev: Some(release.rev.clone()),
        ..world.spec()
    };
    let pinned = Resolved {
        version: None,
        tag: None,
        ..release
    };
    install_plugin_from(&world.plugins(), &spec, &pinned, None, None).unwrap();
    assert_eq!(world.listing(), [""; 0]);
    let err = world.service().unwrap_err().to_string();
    assert!(
        err.contains("demo-daemon") && err.contains("build"),
        "{err}"
    );

    let bin = world.plugins().join(PLUGIN).join("source/bin");
    std::fs::create_dir_all(&bin).unwrap();
    for file in FILES {
        std::fs::write(bin.join(file), "built").unwrap();
    }
    let service = world.service().unwrap().unwrap();
    assert_eq!(service.version, pinned.rev);
    assert_eq!(service.command.program, bin.join("demo-daemon"));

    #[cfg(unix)]
    {
        let real = world.tmp.path().join("real-bin");
        std::fs::rename(&bin, &real).unwrap();
        std::os::unix::fs::symlink(&real, &bin).unwrap();
        let err = world.service().unwrap_err().to_string();
        assert!(err.contains("link"), "{err}");
    }
}

/// A linked checkout can be a project that plugins may change.
#[cfg(unix)]
#[test]
fn a_linked_plugin_or_source_has_no_service() {
    for linked in [PLUGIN.to_owned(), format!("{PLUGIN}/{SOURCE_DIR}")] {
        let world = World::new();
        world.install(&world.publish("1.0.0", "one"), None).unwrap();
        assert!(world.service().unwrap().is_some());
        let folder = world.plugins().join(&linked);
        let checkout = world.tmp.path().join("checkout");
        std::fs::rename(&folder, &checkout).unwrap();
        std::os::unix::fs::symlink(&checkout, &folder).unwrap();
        let err = world.service().unwrap_err().to_string();
        assert!(err.contains("is a link"), "{linked}: {err}");
    }
}

#[test]
fn a_plugin_without_a_service_has_none() {
    let world = World::new();
    let text = manifest();
    world.commit(text.split("[service]").next().unwrap(), "1.0.0");
    let release = Resolved {
        version: Some("1.0.0".into()),
        rev: git(&world.repo(), &["rev-parse", "HEAD"]),
        tag: Some("v1.0.0".into()),
    };
    let manifest = world.install(&release, None).unwrap();
    assert_eq!(manifest.service, None);
    assert_eq!(world.service().unwrap(), None);
    assert!(!services_root(&world.plugins()).exists());
    let missing = installed(&world.plugins(), "other").unwrap_err();
    assert_eq!(missing, PackageError::NotInstalled("other".into()));
}

/// Installs two versions and returns their directories' names, oldest first.
fn two_versions(world: &World) -> [String; 2] {
    ["1.0.0", "1.1.0"].map(|version| {
        let release = world.publish(version, version);
        world
            .install(&release, None)
            .unwrap()
            .service
            .unwrap()
            .version
    })
}

#[test]
fn a_rollback_finds_the_previous_files_without_a_download() {
    let world = World::new();
    let [old, new] = two_versions(&world);
    assert_eq!(world.service().unwrap().unwrap().version, new);
    std::fs::remove_dir_all(world.release()).unwrap();
    assert!(store::restore_previous(&world.plugins(), PLUGIN).unwrap());
    assert_eq!(world.service().unwrap().unwrap().version, old);
}

#[test]
fn pruning_keeps_the_installed_the_previous_and_the_running_version() {
    let world = World::new();
    let [running, previous] = two_versions(&world);
    let release = world.publish("1.2.0", "three");
    let newest = world.install(&release, None).unwrap().service.unwrap();
    let dir = service_dir(&world.plugins(), PLUGIN);
    std::fs::create_dir(dir.join("0.9.0-aaaaaaaaaaaa")).unwrap();
    std::fs::write(dir.join("started.toml"), "").unwrap();

    prune(&world.plugins(), PLUGIN, std::slice::from_ref(&running)).unwrap();
    let kept = [&running, &previous, &newest.version].map(String::as_str);
    assert_eq!(world.listing(), [&kept[..], &["started.toml"]].concat());

    prune(&world.plugins(), PLUGIN, &[]).unwrap();
    assert_eq!(world.listing(), [kept[1], kept[2], "started.toml"]);

    // Without a readable record nobody knows what is in use.
    let record = world.plugins().join(PLUGIN).join("installed.toml");
    std::fs::write(record, "not toml [").unwrap();
    prune(&world.plugins(), PLUGIN, &[]).unwrap();
    assert_eq!(world.listing().len(), 3);
}
