//! Which packages a sync says it is installing.

use super::*;
use crate::packages::manager::Dirs;
use crate::packages::{Catalog, servers::ServerCatalog};

const CATALOG: &str = r#"
[[server]]
name = "by-hand"
command = ["ruvi-test-no-such-server"]
version = "1.0.0"

[[server]]
name = "broken"
command = ["ruvi-test-no-such-server"]
version = "1.0.0"
[server.download.testos]
url = "file:///ruvi-test-no-such-file"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
archive = "binary"
bin = "broken"
"#;

/// Ruvi can't install a server with no build for it: every start would
/// otherwise show an install that never happens.
#[test]
fn a_server_ruvi_cannot_install_reports_no_progress() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = Dirs {
        grammars: tmp.path().join("grammars"),
        servers: tmp.path().join("servers"),
        plugins: tmp.path().join("plugins"),
        lock_file: tmp.path().join("packages.lock"),
        guard: tmp.path().join("guard"),
    };
    let (grammars, servers) = (
        Catalog::default(),
        ServerCatalog::from_toml(CATALOG).unwrap(),
    );
    let manager =
        Manager::open_for(&dirs, &grammars, &servers, false, "testos".to_owned()).unwrap();
    let wanted = Wanted {
        servers: vec!["by-hand".into(), "broken".into()],
        ..Wanted::default()
    };
    let mut announced = Vec::new();
    let report = manager
        .sync_with_progress(&wanted, ProgramRefresh::IfMissing, |_, name| {
            announced.push(name.to_owned());
        })
        .unwrap();
    assert_eq!(announced, ["broken"]);
    assert_eq!(report.missing().count(), 1);
    assert!(report.failed());
}

#[cfg(unix)]
mod program_sync {
    use std::path::PathBuf;
    use std::process::Command;

    use super::*;
    use crate::packages::plugins::release::InstalledBinary;
    use crate::packages::plugins::{MANIFEST_FILE, PluginManifest, PluginSpec, SOURCE_DIR};
    use crate::packages::programs::{self, executable_path, programs_root};
    use crate::packages::servers::{current_platform, sha256_file};
    use crate::packages::sidecars::{
        InstalledSidecar, SIDECAR_FORMAT, SIDECAR_MANIFEST, sidecars_root,
    };

    const REV: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const PROGRAM_BYTES: &[u8] = b"#!/bin/sh\necho ok\n";

    struct Fixture {
        dir: tempfile::TempDir,
        dirs: Dirs,
        fingerprint: String,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let dirs = Dirs {
                grammars: dir.path().join("grammars"),
                servers: dir.path().join("servers"),
                plugins: dir.path().join("plugins"),
                lock_file: dir.path().join("packages.lock"),
                guard: dir.path().join("guard"),
            };
            let mut fixture = Self {
                dir,
                dirs,
                fingerprint: String::new(),
            };
            fixture.fingerprint = fixture.gen_key();
            fixture.write_installed_plugin_and_sidecar("site", "tool");
            fixture
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn gpg(&self, args: &[&str]) -> String {
            use std::os::unix::fs::PermissionsExt;
            let home = self.path("gpg-home");
            std::fs::create_dir_all(&home).unwrap();
            std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
            let out = Command::new("gpg")
                .arg("--homedir")
                .arg(&home)
                .args(["--batch", "--yes", "--quiet", "--pinentry-mode", "loopback"])
                .args(["--passphrase", ""])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).into_owned()
        }

        fn gen_key(&self) -> String {
            self.gpg(&[
                "--quick-gen-key",
                "maker@example.invalid",
                "ed25519",
                "sign",
                "never",
            ]);
            let public = self.path("maker.gpg");
            self.gpg(&["--output", public.to_str().unwrap(), "--export"]);
            self.gpg(&["--with-colons", "--list-keys"])
                .lines()
                .find_map(|line| line.strip_prefix("fpr:"))
                .map(|rest| rest.trim_matches(':').to_owned())
                .unwrap()
        }

        fn write_installed_plugin_and_sidecar(&self, site_name: &str, executable: &str) {
            let plugin_dir = self.dirs.plugins.join("harness");
            let plugin_source = plugin_dir.join(SOURCE_DIR);
            std::fs::create_dir_all(&plugin_source).unwrap();
            let plugin_manifest = PluginManifest {
                format: 1,
                name: "harness".to_owned(),
                url: "https://example.invalid/harness".to_owned(),
                rev: REV.to_owned(),
                version: None,
                binary: None,
            };
            std::fs::write(
                plugin_dir.join(MANIFEST_FILE),
                toml::to_string(&plugin_manifest).unwrap(),
            )
            .unwrap();
            std::fs::write(
                plugin_source.join("ruvi-plugin.toml"),
                "[plugin]\nname = \"harness\"\nversion = \"0.1.0\"\nprotocol = 1\n\n\
                 [run]\ncommand = [\"./harness\"]\n\n[sidecars]\nconfig = \"agents\"\n",
            )
            .unwrap();

            let sidecar_dir = sidecars_root(&self.dirs.plugins)
                .join("harness")
                .join("agent");
            let sidecar_source = sidecar_dir.join(SOURCE_DIR);
            std::fs::create_dir_all(&sidecar_source).unwrap();
            let installed_sidecar = InstalledSidecar {
                format: SIDECAR_FORMAT,
                plugin: "harness".to_owned(),
                name: "agent".to_owned(),
                url: "https://example.invalid/agent".to_owned(),
                version: "0.1.0".to_owned(),
                rev: REV.to_owned(),
                executable: "agent".to_owned(),
                binary: InstalledBinary::default(),
            };
            std::fs::write(
                sidecar_dir.join(MANIFEST_FILE),
                toml::to_string(&installed_sidecar).unwrap(),
            )
            .unwrap();
            std::fs::copy(self.path("maker.gpg"), sidecar_source.join("maker.gpg")).unwrap();
            self.write_sidecar_manifest(site_name, executable);
        }

        fn write_sidecar_manifest(&self, site_name: &str, executable: &str) {
            let sidecar_source = sidecars_root(&self.dirs.plugins)
                .join("harness")
                .join("agent")
                .join(SOURCE_DIR);
            let url = format!("file://{}", self.path(site_name).display());
            let platform = current_platform();
            let text = format!(
                "[sidecar]\nexecutable = \"agent\"\n\n\
                 [program]\nexecutable = \"{executable}\"\nurl = \"{url}\"\n\
                 key = \"maker.gpg\"\nfingerprint = \"{}\"\n\n\
                 [program.platforms]\n\"{platform}\" = \"theirs\"\n",
                self.fingerprint
            );
            std::fs::write(sidecar_source.join(SIDECAR_MANIFEST), text).unwrap();
        }

        fn publish(&self, site_name: &str, version: &str, executable: &str) {
            let site = self.path(site_name);
            let at = site.join(version);
            std::fs::create_dir_all(at.join("theirs")).unwrap();
            let program = at.join("theirs").join(executable);
            std::fs::write(&program, PROGRAM_BYTES).unwrap();
            let sha256 = sha256_file(&program).unwrap();
            let list = at.join("manifest.json");
            let text = format!(
                r#"{{"version":"{version}","platforms":{{"theirs":{{"checksum":"{sha256}","size":1}}}}}}"#
            );
            std::fs::write(&list, text).unwrap();
            self.gpg(&["--detach-sign", list.to_str().unwrap()]);
            std::fs::write(site.join("latest"), format!("{version}\n")).unwrap();
        }

        fn plugin_spec(download: bool) -> PluginSpec {
            let config: toml::Table = toml::from_str(&format!(
                "[agents.agent]\nurl = \"https://example.invalid/agent\"\n\
                 version = \"0.1\"\ndownload = {download}\n"
            ))
            .unwrap();
            PluginSpec {
                name: "harness".to_owned(),
                url: "https://example.invalid/harness".to_owned(),
                rev: Some(REV.to_owned()),
                config,
                ..PluginSpec::default()
            }
        }

        fn wanted(download: bool) -> Wanted {
            Wanted {
                plugins: vec![Self::plugin_spec(download)],
                ..Wanted::default()
            }
        }

        fn open<'a>(&'a self, grammars: &'a Catalog, servers: &'a ServerCatalog) -> Manager<'a> {
            Manager::open(&self.dirs, grammars, servers, false).unwrap()
        }
    }

    #[test]
    fn startup_sync_installs_missing_program_then_skips_remote_checks() {
        let fx = Fixture::new();
        fx.publish("site", "1.0.0", "tool");
        let (grammars, servers) = (Catalog::default(), ServerCatalog::default());
        let wanted = Fixture::wanted(true);
        let root = programs_root(&fx.dirs.plugins);

        // First startup sync installs the missing program and reports progress.
        let mut progress = Vec::new();
        let report = fx
            .open(&grammars, &servers)
            .sync_with_progress(&wanted, ProgramRefresh::IfMissing, |_, name| {
                progress.push(name.to_owned());
            })
            .unwrap();
        assert_eq!(progress, ["harness/agent/tool"]);
        assert!(executable_path(&root, "harness", "agent", "tool").is_file());
        assert!(report.changes.iter().any(|c| {
            c.name == "harness/agent/tool" && c.outcome == Outcome::Installed("1.0.0".into())
        }));

        // Warm startup sync skips remote checks even when `latest` is gone.
        std::fs::remove_file(fx.path("site/latest")).unwrap();
        let mut warm_progress = Vec::new();
        let warm = fx
            .open(&grammars, &servers)
            .sync_with_progress(&wanted, ProgramRefresh::IfMissing, |_, name| {
                warm_progress.push(name.to_owned());
            })
            .unwrap();
        assert_eq!(warm_progress, Vec::<String>::new());
        assert!(!warm.failed(), "{warm:?}");
        assert!(warm.changes.iter().any(|c| {
            c.name == "harness/agent/tool" && c.outcome == Outcome::UpToDate("1.0.0".into())
        }));

        // Explicit CLI `ruvi --sync` checks `<url>/latest` and upgrades.
        fx.publish("site", "2.0.0", "tool");
        let cli_sync = fx.open(&grammars, &servers).sync(&wanted).unwrap();
        assert!(cli_sync.changes.iter().any(|c| {
            c.name == "harness/agent/tool"
                && c.outcome
                    == Outcome::Updated {
                        from: "1.0.0".into(),
                        to: "2.0.0".into(),
                    }
        }));
        assert_eq!(
            programs::read_installed(&root, "harness", "agent")
                .unwrap()
                .version,
            "2.0.0"
        );

        // Explicit CLI `ruvi --update-plugin` also checks `<url>/latest` and upgrades.
        fx.publish("site", "3.0.0", "tool");
        let updated = fx
            .open(&grammars, &servers)
            .with_plugins(vec![Fixture::plugin_spec(true)])
            .update(Kind::Plugin, &["harness".into()])
            .unwrap();
        assert!(updated.changes.iter().any(|c| {
            c.name == "harness/agent/tool"
                && c.outcome
                    == Outcome::Updated {
                        from: "2.0.0".into(),
                        to: "3.0.0".into(),
                    }
        }));
        assert_eq!(
            programs::read_installed(&root, "harness", "agent")
                .unwrap()
                .version,
            "3.0.0"
        );
    }

    #[test]
    fn startup_sync_reinstalls_when_binary_missing_or_decl_changes() {
        let fx = Fixture::new();
        fx.publish("site", "1.0.0", "tool");
        let (grammars, servers) = (Catalog::default(), ServerCatalog::default());
        let wanted = Fixture::wanted(true);
        let root = programs_root(&fx.dirs.plugins);

        fx.open(&grammars, &servers)
            .sync_with_progress(&wanted, ProgramRefresh::IfMissing, |_, _| {})
            .unwrap();

        // Missing executable on disk triggers reinstall.
        let bin = executable_path(&root, "harness", "agent", "tool");
        std::fs::remove_file(&bin).unwrap();
        let mut progress = Vec::new();
        let report = fx
            .open(&grammars, &servers)
            .sync_with_progress(&wanted, ProgramRefresh::IfMissing, |_, name| {
                progress.push(name.to_owned());
            })
            .unwrap();
        assert_eq!(progress, ["harness/agent/tool"]);
        assert!(bin.is_file());
        assert!(report.changes.iter().any(|c| {
            c.name == "harness/agent/tool" && c.outcome == Outcome::Installed("1.0.0".into())
        }));

        // Changed executable name triggers install of the new executable.
        fx.publish("site", "1.0.0", "tool-v2");
        fx.write_sidecar_manifest("site", "tool-v2");
        let mut progress = Vec::new();
        fx.open(&grammars, &servers)
            .sync_with_progress(&wanted, ProgramRefresh::IfMissing, |_, name| {
                progress.push(name.to_owned());
            })
            .unwrap();
        assert_eq!(progress, ["harness/agent/tool-v2"]);
        assert!(executable_path(&root, "harness", "agent", "tool-v2").is_file());

        // Changed program URL triggers install from the new URL.
        fx.publish("site2", "2.0.0", "tool-v2");
        fx.write_sidecar_manifest("site2", "tool-v2");
        let mut progress = Vec::new();
        let report = fx
            .open(&grammars, &servers)
            .sync_with_progress(&wanted, ProgramRefresh::IfMissing, |_, name| {
                progress.push(name.to_owned());
            })
            .unwrap();
        assert_eq!(progress, ["harness/agent/tool-v2"]);
        assert!(report.changes.iter().any(|c| {
            c.name == "harness/agent/tool-v2"
                && c.outcome
                    == Outcome::Updated {
                        from: "1.0.0".into(),
                        to: "2.0.0".into(),
                    }
        }));
    }

    #[test]
    fn download_false_skips_program_in_startup_and_cli_sync() {
        let fx = Fixture::new();
        let (grammars, servers) = (Catalog::default(), ServerCatalog::default());
        let wanted = Fixture::wanted(false);
        let root = programs_root(&fx.dirs.plugins);

        let mut progress = Vec::new();
        let startup = fx
            .open(&grammars, &servers)
            .sync_with_progress(&wanted, ProgramRefresh::IfMissing, |_, name| {
                progress.push(name.to_owned());
            })
            .unwrap();
        assert_eq!(progress, Vec::<String>::new());
        assert!(!startup.failed());
        assert_eq!(programs::read_installed(&root, "harness", "agent"), None);

        let cli = fx.open(&grammars, &servers).sync(&wanted).unwrap();
        assert!(!cli.failed());
        assert_eq!(programs::read_installed(&root, "harness", "agent"), None);
    }
}
