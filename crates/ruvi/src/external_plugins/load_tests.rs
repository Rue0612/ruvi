//! Which plugins that ask for sites are started (decision 0057).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::packages::plugins::{PluginProjectOverride, PluginSpec};
use ruvi_core::sandbox::SandboxLauncher;
use ruvi_core::site::{Site, blocked_sites_message};

#[cfg(target_os = "linux")]
use super::keep_from_services;
#[cfg(unix)]
use super::keep_own_files_read_only;
use crate::config::{RuviConfig, XdgPaths};
use crate::external_plugins::Externals;
#[cfg(unix)]
use ruvi_core::plugin_api::{Capability, Grants};

const REV: &str = "0123456789012345678901234567890123456789";

/// Loads a plugin whose manifest lists a site, with everything the user could
/// set to let it run. Returns whether it was registered, and the messages.
fn load(sandbox: &SandboxLauncher) -> (bool, Vec<String>) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        state_dir: tmp.path().join("state"),
    };
    let package = paths.plugins_dir().join("demo");
    let source = package.join("source");
    std::fs::create_dir_all(&source).unwrap();
    let installed = format!(
        "format = 1\nname = \"demo\"\nurl = \"https://example.com/demo\"\nrev = \"{REV}\"\n"
    );
    std::fs::write(package.join("installed.toml"), installed).unwrap();
    std::fs::write(
        source.join("ruvi-plugin.toml"),
        "[plugin]\nname = \"demo\"\nversion = \"0.1.0\"\nprotocol = 1\n\
         [run]\ncommand = [\"demo\"]\n\
         [permissions]\nsites = [\"api.example.com\"]\n",
    )
    .unwrap();
    let config = RuviConfig::default().with_plugins(vec![PluginSpec {
        name: "demo".to_owned(),
        url: "https://example.com/demo".to_owned(),
        rev: Some(REV.to_owned()),
        sites: vec!["api.example.com".parse().unwrap()],
        allow_unsandboxed: true,
        ..PluginSpec::default()
    }]);
    let (wake, changed) = (Arc::new(|| {}), Arc::new(|_| {}));
    let (loaded, messages) = Externals::load(&config, &paths, None, Some(sandbox), wake, changed);
    (loaded.is_some_and(|it| it.declares("demo")), messages)
}

/// Why: where Ruvi can't keep a plugin to its sites, the user's other
/// settings must not start it.
#[test]
fn a_plugin_with_sites_needs_bubblewrap() {
    let mut launcher = SandboxLauncher::default();
    let (registered, messages) = load(&launcher);
    assert!(!registered);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].starts_with("Plugin demo was not started: keeping it to the sites"));

    launcher.bubblewrap = Some(PathBuf::from("/usr/bin/bwrap"));
    assert_eq!(load(&launcher), (true, Vec::new()));
}

/// Why: a line written in the wrong table would change nothing.
#[test]
fn the_message_names_the_table_that_decides_the_sites() {
    let project = |path: &str, sites| PluginProjectOverride {
        path: path.to_owned(),
        sites,
        ..PluginProjectOverride::default()
    };
    let spec = PluginSpec {
        name: "demo".to_owned(),
        projects: vec![project("/work", Some(Vec::new())), project("/play", None)],
        ..PluginSpec::default()
    };
    let said = |root: Option<&str>| {
        let requested: Site = "api.example.com".parse().unwrap();
        let root = root.map(Path::new);
        let resolved =
            root.map_or_else(|| spec.resolved_global(), |r| spec.resolved_for_project(r));
        let table = spec.sites_table(root);
        blocked_sites_message("demo", &[requested], &resolved.sites, &table).unwrap()
    };

    assert!(said(None).contains("under [plugin.demo] in"));
    assert!(said(Some("/play/app")).contains("under [plugin.demo] in"));
    assert!(
        said(Some("/work/app")).contains("under [[plugin.demo.projects]] with path = \"/work\" in"),
        "{}",
        said(Some("/work/app"))
    );
}

/// Why: a plugin that writes `config.toml` would allow itself anything, now
/// that saving the file applies its `sites`.
#[cfg(unix)]
#[test]
fn a_project_that_holds_the_config_is_read_only_for_plugins() {
    let tmp = tempfile::tempdir().unwrap();
    let dotfiles = tmp.path().join("dotfiles");
    let elsewhere = tmp.path().join("elsewhere");
    std::fs::create_dir_all(dotfiles.join("ruvi")).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(dotfiles.join("ruvi/config.toml"), "").unwrap();
    // The usual dotfiles setup: the config folder is a link into the project.
    let linked = tmp.path().join("config");
    std::os::unix::fs::symlink(dotfiles.join("ruvi"), &linked).unwrap();
    let writes = |config: &Path, root: &Path| {
        let asked = [Capability::ProjectWrite];
        let mut grants = Grants::resolve(&asked, &asked);
        let folder = config.parent().unwrap().to_path_buf();
        let paths = XdgPaths::from_dirs(folder, "/no-data".into(), "/no-state".into());
        let taken = keep_own_files_read_only(&mut grants, &paths, Some(root)).is_some();
        assert_eq!(taken, !grants.granted.contains(&Capability::ProjectWrite));
        assert_eq!(taken, grants.granted.contains(&Capability::ProjectRead));
        !taken
    };

    assert!(!writes(&dotfiles.join("ruvi/config.toml"), &dotfiles));
    assert!(!writes(&linked.join("config.toml"), &dotfiles));
    // A link inside the project that points outside can be replaced too.
    assert!(!writes(&linked.join("config.toml"), tmp.path()));
    assert!(writes(&linked.join("config.toml"), &elsewhere));
}

/// Why: a program that can only read a folder can still connect to a socket in
/// it, and the process there has the user's rights.
#[cfg(target_os = "linux")]
#[test]
fn a_project_with_the_socket_of_the_services_is_kept_from_plugins() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state/ruvi");
    std::fs::create_dir_all(&state).unwrap();
    let paths = XdgPaths::from_dirs("/no-config".into(), "/no-data".into(), state.clone());
    let left = |root: &Path| {
        let asked = [
            Capability::ProjectRead,
            Capability::GitWrite,
            Capability::Ui,
        ];
        let mut grants = Grants::resolve(&asked, &asked);
        let lost = keep_from_services(&mut grants, &paths, Some(root)).is_some();
        assert_eq!(lost, grants.granted.len() == 1, "{grants:?}");
        assert!(grants.granted.contains(&Capability::Ui));
        !lost
    };
    assert!(!left(tmp.path()));
    assert!(!left(&state));
    assert!(!left(Path::new("/")));
    assert!(left(&tmp.path().join("state/other")));
}

/// Why: a plugin that writes the programs of a service, or the list of those
/// the user allowed, would run anything outside its sandbox.
#[cfg(unix)]
#[test]
fn what_ruvi_installed_is_read_only_for_plugins() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("share/ruvi");
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        data.clone(),
        tmp.path().join("state/ruvi"),
    );
    let writes = |root: &Path| {
        let asked = [Capability::ProjectWrite];
        let mut grants = Grants::resolve(&asked, &asked);
        let _ = keep_own_files_read_only(&mut grants, &paths, Some(root));
        grants.granted.contains(&Capability::ProjectWrite)
    };
    for inside in [
        "plugin-services/demo/1.0.0",
        "plugins/demo/source/target",
        "plugin-data/demo/worktrees/fix",
    ] {
        std::fs::create_dir_all(data.join(inside)).unwrap();
    }
    std::fs::create_dir_all(tmp.path().join("state/ruvi")).unwrap();
    std::os::unix::fs::symlink(data.join("plugin-services"), tmp.path().join("link")).unwrap();

    assert!(!writes(&tmp.path().join("share")));
    assert!(!writes(&data));
    assert!(!writes(&data.join("plugin-services")));
    assert!(!writes(&data.join("plugin-services/demo/1.0.0")));
    assert!(!writes(&data.join("plugins/demo/source")));
    assert!(!writes(&tmp.path().join("link/demo")));
    assert!(writes(&data.join("plugin-data/demo/worktrees/fix")));
    // The logs are there: a link in their place would point Ruvi elsewhere.
    assert!(!writes(&tmp.path().join("state")));
    assert!(!writes(&tmp.path().join("state/ruvi")));

    // The data folder can be a link, and hold no service yet.
    std::fs::remove_dir_all(data.join("plugin-services")).unwrap();
    let kept = tmp.path().join("dotfiles");
    std::fs::rename(tmp.path().join("share"), &kept).unwrap();
    std::os::unix::fs::symlink(&kept, tmp.path().join("share")).unwrap();
    assert!(!writes(&kept));
    assert!(!writes(&kept.join("ruvi")));
    std::fs::remove_dir_all(kept.join("ruvi/plugins")).unwrap();
    assert!(!writes(&kept));
}
