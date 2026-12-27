//! What Ruvi finds out before a service starts, when it asks, and how a
//! removal goes. A service that runs is in `tests/services.rs`.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use ruvi_core::packages::manager::{Kind, Manager, Outcome};
use ruvi_core::packages::servers::ServerCatalog;
use ruvi_core::packages::{Catalog, PackageError};
use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::ProjectRoot;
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
            fs::create_dir(tmp.path().join(dir)).unwrap();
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
        fs::create_dir_all(&bin).unwrap();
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

    fn start(&self) -> Result<Start, String> {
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

/// Why: a user who says no, or nothing, must not get a process either.
#[test]
fn nothing_starts_before_the_user_said_yes() {
    let rig = Rig::new();
    let Ok(Start::Ask(question)) = rig.start() else {
        panic!("it must ask");
    };
    assert_eq!((&*question.program, &*question.url), ("demod", URL));
    assert!(question.project.ends_with("project"), "{question:?}");
    let granted = [Capability::ProjectRead, Capability::Exec];
    assert!(granted.iter().all(|cap| question.granted.contains(cap)));
    assert_eq!(question.granted.len(), granted.len());
    assert_eq!(question.env, ["MY_VAR"]);
    assert!(!process::runs(rig.home()));
}

#[test]
fn another_repository_or_plugin_asks_again() {
    let rig = Rig::new();
    rig.services.allow(PLUGIN, URL).unwrap();
    rig.services.allow("other", "https://evil.example").unwrap();
    rig.install("https://evil.example", SERVICE_TABLES);
    assert!(matches!(rig.start(), Ok(Start::Ask(q)) if q.url == "https://evil.example"));
}

#[test]
fn a_broken_list_of_yeses_is_no_yes() {
    let rig = Rig::new();
    rig.services.allow(PLUGIN, URL).unwrap();
    fs::write(rig.services.allowed_file(), "not toml [").unwrap();
    assert!(matches!(rig.start(), Ok(Start::Ask(_))));
}

#[test]
fn the_yes_of_one_plugin_keeps_the_others() {
    let rig = Rig::new();
    rig.services.allow(PLUGIN, URL).unwrap();
    rig.services.allow("other", URL).unwrap();
    rig.services.forget("other").unwrap();
    assert!(rig.services.is_allowed(PLUGIN, URL));
    assert!(!rig.services.is_allowed("other", URL));
    let mode = fs::metadata(rig.services.allowed_file()).unwrap();
    assert_eq!(mode.permissions().mode() & 0o777, 0o600);
}

/// Why: a question about something that then doesn't run helps nobody.
#[test]
fn what_config_toml_does_not_give_is_said_before_the_question() {
    let rig = Rig::new();
    rig.configure("allow = [\"project-read\"]");
    let said = rig.start().unwrap_err();
    assert!(
        said.contains("`exec`") && said.contains("config.toml"),
        "{said}"
    );

    fs::write(rig.services.paths.config_file(), "").unwrap();
    let said = rig.start().unwrap_err();
    assert!(said.contains("[plugin.demo]"), "{said}");
    assert!(!process::runs(rig.home()));
}

#[test]
fn a_removal_forgets_the_yes_and_keeps_the_data() {
    let rig = Rig::new();
    let data = rig.services.paths.plugin_data_dir(PLUGIN);
    fs::create_dir_all(&data).unwrap();
    rig.services.allow(PLUGIN, URL).unwrap();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert!(!rig.is_installed());
    assert!(!rig.services.is_allowed(PLUGIN, URL));
    assert!(data.is_dir());
    assert!(!process::runs(rig.home()), "it starts none for this");
}

#[test]
fn a_removal_asks_the_process_that_runs() {
    if !available(&[Need::UnixSocket]) {
        return;
    }
    let rig = Rig::new();
    let window = process::window(rig.home());
    window.start().unwrap();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert!(process::is_connected(&window));
}

/// Why: deleting the files of a service that may still run would hide it.
#[test]
fn a_process_out_of_reach_keeps_the_plugin() {
    let mut rig = Rig::new();
    rig.services.allow(PLUGIN, URL).unwrap();
    let _lock = process::lock(rig.home());
    rig.services.process = process::impatient_window(rig.home());
    let Outcome::Failed(PackageError::Plugin { message, .. }) = rig.remove() else {
        panic!("it must fail");
    };
    assert!(message.contains("cannot end its service"), "{message}");
    assert!(rig.is_installed());
    assert!(rig.services.is_allowed(PLUGIN, URL));

    // A plugin that has no service has nothing to wait for.
    rig.install(URL, "");
    assert_eq!(rig.remove(), Outcome::Removed);
}
