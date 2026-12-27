//! Tests for the `[plugin.<name>]` tables and `[plugin_host]`.

use ruvi_core::packages::plugins::{MANIFEST_FILE, PLUGIN_FORMAT};

use super::super::run_plugins;
use super::*;
use crate::cli::PluginCommand;
use crate::config::XdgPaths;

const REV: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn parse(toml: &str) -> RuviConfig {
    toml::from_str(toml).expect("config parses")
}

/// The name comes from the header, and the plugin's own options stay with
/// it whatever the order in the file (the bug that rejected a whole config).
#[test]
fn keyed_tables_name_the_plugin_and_keep_its_config_in_place() {
    let config = parse(&format!(
        r#"
[plugin.harness.config.backends.claude]
model = "x"

[plugin.harness]
url = "https://example.com/h"
rev = "{REV}"
allow = ["ui"]
"#
    ));
    assert_eq!(config_problems(&config), Vec::<String>::new());
    let specs = plugin_specs(&config);
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0].name, "harness");
    assert!(specs[0].config.contains_key("backends"));
}

/// The host settings live in `[plugin_host]`, apart from the plugin tables,
/// and a misspelled setting is an error rather than ignored.
#[test]
fn host_settings_have_their_own_table() {
    let config = parse(&format!(
        "[plugin_host]\nmax_restarts = 7\n[plugin.a]\nurl = \"https://example.com/a\"\nrev = \"{REV}\"\n"
    ));
    assert_eq!(config.plugin_host.max_restarts, 7);
    assert_eq!(config.plugin.len(), 1);
    assert!(toml::from_str::<RuviConfig>("[plugin_host]\nmax_restart = 7\n").is_err());
}

#[test]
fn bad_names_are_reported() {
    let config = parse(&format!(
        r#"
[plugin.a]
name = "b"
url = "https://example.com/a"
rev = "{REV}"

[plugin."bad name"]
url = "https://example.com/a"
rev = "{REV}"

[plugin.c]
url = "https://example.com/c"
rev = "{REV}"
"#
    ));
    let problems = config_problems(&config);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains("[plugin.a]") && p.contains("section header"))
    );
    assert!(problems.iter().any(|p| p.contains("bad name")));
    let names: Vec<_> = plugin_specs(&config).into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["c"]);
}

/// Startup gates the external plugin host on this: a `[plugin.<name>]`
/// table counts, host settings alone and the removed `[plugins]` do not.
#[test]
fn only_plugin_tables_declare_plugins() {
    let entry = format!("url = \"https://example.com/h\"\nrev = \"{REV}\"\n");
    assert!(declares_plugins(&parse(&format!(
        "[plugin.harness]\n{entry}"
    ))));
    assert!(!declares_plugins(&parse(&format!(
        "[plugins.harness]\n{entry}"
    ))));
    assert!(!declares_plugins(&parse(
        "[plugin_host]\nmax_restarts = 7\n"
    )));
}

/// An installed plugin declared as `[plugin.<name>]` is listed once, not
/// again as an installed plugin that `config.toml` does not mention.
#[test]
fn listing_does_not_repeat_an_installed_keyed_plugin() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let installed = paths.plugins_dir().join("harness");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(
        installed.join(MANIFEST_FILE),
        format!(
            "format = {PLUGIN_FORMAT}\nname = \"harness\"\nurl = \"https://example.com/h\"\nrev = \"{REV}\"\n"
        ),
    )
    .unwrap();
    let config = parse(&format!(
        "[plugin.harness]\nurl = \"https://example.com/h\"\nrev = \"{REV}\"\n"
    ));

    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_plugins(&PluginCommand::List, &paths, &config, &mut out, &mut err);

    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    // Count its rows: the header names the data folder, whose path may hold
    // the same word.
    let rows = out
        .lines()
        .filter(|line| line.trim_start().starts_with("harness"));
    assert_eq!(rows.count(), 1, "{out}");
    assert!(out.contains("installed"), "{out}");
    assert!(!out.contains("not in config.toml"), "{out}");
}
