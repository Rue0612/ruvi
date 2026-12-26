//! Which plugins that ask for sites are started (decision 0057).

use std::path::PathBuf;
use std::sync::Arc;

use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::sandbox::SandboxLauncher;

use crate::config::{RuviConfig, XdgPaths};
use crate::external_plugins::Externals;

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
