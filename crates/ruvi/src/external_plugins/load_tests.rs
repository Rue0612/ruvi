//! Which plugins that ask for sites are started (decision 0057).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::packages::plugins::{PluginProjectOverride, PluginSpec};
use ruvi_core::sandbox::{ProjectRoot, SandboxLauncher};
use ruvi_core::site::{Site, blocked_sites_message};

#[cfg(target_os = "linux")]
use super::keep_from_services;
use super::resolve;
#[cfg(unix)]
use super::{data_folders, keep_in_project, own_files};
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
        let requested: [Site; 1] = ["api.example.com".parse().unwrap()];
        let root = root.map(|root| ProjectRoot::new(Path::new(root)));
        let root = root.as_ref();
        let resolved =
            root.map_or_else(|| spec.resolved_global(), |r| spec.resolved_for_project(r));
        let table = spec.sites_table(root);
        blocked_sites_message("demo", &requested, &resolved.sites, &table).unwrap()
    };

    assert!(said(None).contains("under [plugin.demo] in"));
    assert!(said(Some("/play/app")).contains("under [plugin.demo] in"));
    assert!(
        said(Some("/work/app")).contains("under [[plugin.demo.projects]] with path = \"/work\" in"),
        "{}",
        said(Some("/work/app"))
    );
}

/// What the plugin `demo` loses in the project at `root`.
#[cfg(unix)]
fn keep(grants: &mut Grants, paths: &XdgPaths, root: &Path) -> Vec<String> {
    let own = own_files(paths, ["demo".to_owned()].into_iter());
    let data = paths.plugin_data_dir("demo");
    let root = ProjectRoot::new(root).checked_against(&data_folders(paths));
    keep_in_project(grants, Some(&root), &data, &own)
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
        let taken = !keep(&mut grants, &paths, root).is_empty();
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
        let asked = [Capability::ProjectRead, Capability::Ui];
        let mut grants = Grants::resolve(&asked, &asked);
        let lost = keep_from_services(&mut grants, &paths, Some(&ProjectRoot::new(root))).is_some();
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
        let _ = keep(&mut grants, &paths, root);
        grants.granted.contains(&Capability::ProjectWrite)
    };
    for inside in [
        "plugin-services/demo/1.0.0",
        "plugins/demo/source/target",
        "plugin-data/demo/worktrees/fix",
        "servers/rust-analyzer",
        "grammars/rust",
        "plugin-sidecars/demo/agent/bin",
        "plugin-programs/demo/tool/bin",
        "added-later/demo",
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
    assert!(!writes(&data.join("servers/rust-analyzer")));
    assert!(!writes(&data.join("grammars")));
    // Nothing has to be listed to be protected.
    for folder in ["plugin-sidecars", "plugin-programs", "added-later"] {
        assert!(!writes(&data.join(folder)), "{folder}");
        assert!(!writes(&data.join(folder).join("demo")), "{folder}");
    }
    assert!(!writes(&data.join("plugin-data")));
    assert!(writes(&data.join("plugin-data/demo/worktrees/fix")));
    // The logs are there: a link in their place would point Ruvi elsewhere.
    assert!(!writes(&tmp.path().join("state")));
    assert!(!writes(&tmp.path().join("state/ruvi")));

    // The user can keep one of these folders elsewhere.
    let elsewhere = tmp.path().join("elsewhere");
    std::fs::rename(data.join("plugin-programs"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, data.join("plugin-programs")).unwrap();
    assert!(!writes(&elsewhere.join("demo")));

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

/// Why: the user picks the project, never a plugin.
#[cfg(unix)]
#[test]
fn a_link_in_a_plugins_folder_opens_no_project() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let paths = XdgPaths::from_dirs("/no-config".into(), data.clone(), "/no-state".into());
    let project = tmp.path().join("project");
    let own = data.join("plugin-data/demo");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(own.join("real")).unwrap();
    std::os::unix::fs::symlink(&project, own.join("away")).unwrap();
    std::os::unix::fs::symlink("real", own.join("near")).unwrap();
    std::os::unix::fs::symlink(&project, tmp.path().join("mine")).unwrap();
    let asked = [Capability::ProjectRead, Capability::ProjectWrite];
    let left = |root: &Path| {
        let mut grants = Grants::resolve(&asked, &asked);
        let told = keep(&mut grants, &paths, root);
        (grants.granted.len(), told.len())
    };
    assert_eq!(left(&own.join("away")), (0, 1));
    // Through the user's own link, or a name taken back with `..`.
    std::os::unix::fs::symlink(own.join("away"), tmp.path().join("chain")).unwrap();
    assert_eq!(left(&tmp.path().join("chain")), (0, 1));
    assert_eq!(left(&own.join("real/../away")), (0, 1));
    for fine in [own.join("near"), tmp.path().join("mine"), project] {
        assert_eq!(left(&fine), (2, 0), "{}", fine.display());
    }

    // The user can keep a plugin's folder elsewhere.
    let moved = tmp.path().join("moved");
    std::fs::rename(&own, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &own).unwrap();
    assert_eq!(left(&own.join("real")), (2, 0));
    assert_eq!(left(&moved.join("away")), (0, 1));
}

/// A link can't be kept from changing, so the project is only read.
#[cfg(unix)]
#[test]
fn a_project_whose_git_folder_is_a_link_is_read_only() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs("/no-c".into(), "/no-d".into(), "/no-s".into());
    let root = tmp.path().join("project");
    let git = root.join(".git");
    std::fs::create_dir_all(&git).unwrap();
    let asked = [Capability::ProjectWrite];
    let left = || {
        let mut grants = Grants::resolve(&asked, &asked);
        let told = keep(&mut grants, &paths, &root).join("; ");
        (grants.granted.into_iter().collect::<Vec<_>>(), told)
    };
    assert_eq!(left(), (asked.to_vec(), String::new()));

    std::fs::rename(&git, tmp.path().join("git")).unwrap();
    std::os::unix::fs::symlink(tmp.path().join("git"), &git).unwrap();
    let (granted, told) = left();
    assert_eq!(granted, [Capability::ProjectRead]);
    assert!(told.contains("can only read this project: "), "{told}");
}

/// Why: the next plugin would start through whatever is there.
#[cfg(unix)]
#[test]
fn a_project_with_the_running_ruvi_is_read_only() {
    let program = std::env::current_exe().unwrap();
    let paths = XdgPaths::from_dirs("/no-c".into(), "/no-d".into(), "/no-s".into());
    let asked = [Capability::ProjectWrite];
    let mut grants = Grants::resolve(&asked, &asked);
    let told = keep(&mut grants, &paths, program.parent().unwrap()).join("");
    assert!(told.contains("the ruvi program itself"), "{told}");
    assert!(!grants.granted.contains(&Capability::ProjectWrite));
}

/// Why: writing a site where it already is, or for every project, is not what
/// helps when a link took it away.
#[cfg(unix)]
#[test]
fn a_site_lost_to_a_link_is_explained() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let (project, data) = (base.join("project"), base.join("data"));
    std::fs::create_dir(&project).unwrap();
    std::fs::create_dir(&data).unwrap();
    std::os::unix::fs::symlink(&project, data.join("away")).unwrap();
    let sites: Vec<Site> = vec!["api.example.com".parse().unwrap()];
    let spec = PluginSpec {
        name: "demo".to_owned(),
        projects: vec![PluginProjectOverride {
            path: project.to_str().unwrap().to_owned(),
            sites: Some(sites.clone()),
            ..PluginProjectOverride::default()
        }],
        ..PluginSpec::default()
    };
    let open = |path: &Path| ProjectRoot::new(path).checked_against(std::slice::from_ref(&data));
    let given = crate::external_plugins::sites::resolve(&spec, &sites, Some(&open(&project)));
    assert_eq!((given.0.len(), given.1), (1, None));
    let away = open(&data.join("away"));
    let (given, said) = crate::external_plugins::sites::resolve(&spec, &sites, Some(&away));
    assert!(given.is_empty());
    let said = said.unwrap();
    assert!(
        said.contains("a link in a plugin's folder led here"),
        "{said}"
    );

    // A site that no table lists still has to be written in one.
    let linked = PluginSpec {
        projects: vec![PluginProjectOverride {
            path: data.join("away").to_str().unwrap().to_owned(),
            sites: Some(Vec::new()),
            ..PluginProjectOverride::default()
        }],
        ..spec
    };
    let own = open(&project);
    let (_, said) = crate::external_plugins::sites::resolve(&linked, &sites, Some(&own));
    assert!(said.unwrap().contains("under [plugin.demo] in"));
}

/// Why: a plugin without the text would work as if the user wrote nothing.
#[test]
fn a_plugin_whose_file_is_missing_is_not_started() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        state_dir: tmp.path().join("state"),
    };
    let file = tmp.path().join("rules.md");
    let mut named = toml::Table::new();
    named.insert("file".to_owned(), file.display().to_string().into());
    let mut spec = PluginSpec {
        name: "demo".to_owned(),
        ..PluginSpec::default()
    };
    spec.config.insert("rules".to_owned(), named.into());
    let refused = resolve(&spec, &paths, None).unwrap_err().to_string();
    assert!(refused.contains("no such file"), "{refused}");

    std::fs::write(&file, "Test it.").unwrap();
    let resolved = resolve(&spec, &paths, None).unwrap();
    assert_eq!(resolved.config["rules"].as_str(), Some("Test it."));
}
