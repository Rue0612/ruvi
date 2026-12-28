//! What Ruvi finds out before a service starts, and how a removal goes. A service that runs is in `tests/services.rs`.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use ruvi_core::packages::manager::{Kind, Manager, Outcome};
use ruvi_core::packages::servers::ServerCatalog;
use ruvi_core::packages::services::service_dir;
use ruvi_core::packages::{Catalog, PackageError};
use ruvi_core::persistence::create_private_dir;
use ruvi_core::sandbox::ProjectRoot;
use ruvi_protocols::plugin::ServiceStartResult;
use tempfile::TempDir;

use super::*;
use crate::services_process::tests as process;

#[path = "../../../test-support/needs.rs"]
pub(crate) mod needs;

use needs::{Need, available};

const PLUGIN: &str = "demo";
const URL: &str = "https://example.com/demo";
const REV: &str = "0123456789012345678901234567890123456789";

/// The `[service]` of a plugin whose files are beside `bin/run.sh`.
pub(crate) const SERVICE_TABLES: &str = r#"
[service]
command = ["demod", "serve"]
request = ["project-read", "exec"]

[service.files.demod]
x86_64-linux = "demod-x86_64-linux"
aarch64-linux = "demod-aarch64-linux"
aarch64-macos = "demod-aarch64-macos"
x86_64-macos = "demod-x86_64-macos"
"#;

const MANIFEST: &str = r#"
[plugin]
name = "demo"
version = "0.1.0"
protocol = 1

[run]
command = ["bin/run.sh"]
"#;

struct Rig {
    /// Deleted at the end.
    tmp: TempDir,
    services: Services,
}

impl Rig {
    /// The plugin installed, and allowed in `config.toml`. No process runs.
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["run", "project", "config"] {
            create_private_dir(&tmp.path().join(dir)).unwrap();
        }
        let process = process::window(tmp.path());
        let services = Services::with_process(process::paths(tmp.path()), process);
        let rig = Self { tmp, services };
        rig.install(URL, SERVICE_TABLES);
        rig.configure("allow = [\"project-read\", \"exec\"]");
        rig
    }

    fn install(&self, url: &str, service: &str) {
        let package = self.services.paths.plugins_dir().join(PLUGIN);
        let bin = package.join("source/bin");
        create_private_dir(&bin).unwrap();
        let program = bin.join("demod");
        fs::write(&program, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let installed =
            format!("format = 1\nname = \"{PLUGIN}\"\nurl = \"{url}\"\nrev = \"{REV}\"\n");
        fs::write(package.join("installed.toml"), installed).unwrap();
        let manifest = format!("{MANIFEST}{service}");
        fs::write(package.join("source/ruvi-plugin.toml"), manifest).unwrap();
    }

    /// Writes a `config.toml` with the keys `service` in the service's table.
    fn configure(&self, service: &str) {
        let config = format!(
            "[plugin.demo]\nurl = \"{URL}\"\nrev = \"{REV}\"\nenv = [\"MY_VAR\"]\n\
             [plugin.demo.service]\n{service}\n"
        );
        fs::write(self.services.paths.config_file(), config).unwrap();
    }

    fn start(&self) -> Result<ServiceStartResult, String> {
        let project = ProjectRoot::new(&self.tmp.path().join("project"));
        self.services.start(PLUGIN, &project)
    }

    fn remove(&self) -> Outcome {
        let dirs = crate::packages::dirs(&self.services.paths);
        let (grammars, servers) = (Catalog::default(), ServerCatalog::default());
        let manager = Manager::open(&dirs, &grammars, &servers, true).unwrap();
        let names = [PLUGIN.to_owned()];
        let report = self.services.remove(&manager, Kind::Plugin, &names);
        report.unwrap().changes.remove(0).outcome
    }

    fn is_installed(&self) -> bool {
        self.services.paths.plugins_dir().join(PLUGIN).is_dir()
    }

    fn home(&self) -> &Path {
        self.tmp.path()
    }
}

/// Why: `config.toml` is the user's only yes, so without it not even the
/// process that manages services may start.
#[test]
fn what_config_toml_does_not_give_starts_nothing() {
    let rig = Rig::new();
    rig.configure("allow = [\"project-read\"]");
    let said = rig.start().unwrap_err();
    assert!(
        said.contains("`exec`") && said.contains("config.toml"),
        "{said}"
    );

    let plugin = format!("[plugin.demo]\nurl = \"{URL}\"\nrev = \"{REV}\"\n");
    fs::write(rig.services.paths.config_file(), plugin).unwrap();
    let said = rig.start().unwrap_err();
    assert!(said.contains("[plugin.demo.service]"), "{said}");

    fs::write(rig.services.paths.config_file(), "").unwrap();
    let said = rig.start().unwrap_err();
    assert!(said.contains("[plugin.demo]"), "{said}");
    assert!(!process::runs(rig.home()));
}

#[test]
fn a_removal_keeps_the_data() {
    let rig = Rig::new();
    let data = rig.services.paths.plugin_data_dir(PLUGIN);
    create_private_dir(&data).unwrap();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert!(!rig.is_installed());
    assert!(data.is_dir());
    assert!(!process::runs(rig.home()), "it starts none for this");
}

#[test]
fn a_removal_asks_the_process_that_runs() {
    if !available(&[Need::UnixSocket]) {
        return;
    }
    let rig = Rig::new();
    // Its newest version may have no service, and the old one still works.
    for service in [SERVICE_TABLES, ""] {
        rig.install(URL, service);
        let had_one = rig.services.paths.plugins_dir();
        create_private_dir(&service_dir(&had_one, PLUGIN)).unwrap();
        let asked = process::stand_in(rig.home(), "\"held\"");
        let lock = process::lock(rig.home());
        assert_eq!(rig.remove(), Outcome::Removed);
        let said = asked.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(said.contains("service/hold"), "{said}");
        drop(lock);
        process::forget_stand_in(rig.home());
    }
}

/// Why: a user who takes a permission away must know that it isn't gone yet.
#[test]
fn a_refusal_says_that_an_older_one_still_runs() {
    let rig = Rig::new();
    rig.configure("allow = []");
    let refused = rig.start().unwrap_err();
    assert!(!refused.contains("already runs"), "{refused}");

    let project = ProjectRoot::new(&rig.home().join("project"));
    let client = rig.services.process.client_socket(PLUGIN, &project);
    let client = client.unwrap();
    create_private_dir(client.parent().unwrap()).unwrap();
    fs::write(&client, "").unwrap();
    let refused = rig.start().unwrap_err();
    assert!(refused.contains("already runs"), "{refused}");
}

/// Why: deleting the files of a service that may still run would hide it.
#[test]
fn a_process_out_of_reach_keeps_the_plugin() {
    let mut rig = Rig::new();
    let _lock = process::lock(rig.home());
    rig.services.process = process::impatient_window(rig.home());
    let Outcome::Failed(PackageError::Plugin { message, .. }) = rig.remove() else {
        panic!("it must fail");
    };
    assert!(message.contains("cannot end its service"), "{message}");
    assert!(rig.is_installed());

    // A plugin that has no service has nothing to wait for.
    rig.install(URL, "");
    assert_eq!(rig.remove(), Outcome::Removed);
}
