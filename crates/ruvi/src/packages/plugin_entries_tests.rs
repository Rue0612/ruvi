//! Tests for the `[plugins.<name>]` form and the deprecated `[[plugin]]` form.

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
[plugins.harness.config.backends.claude]
model = "x"

[plugins.harness]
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
    assert_eq!(deprecated_form_warning(&config), None);
}

/// `[plugins]` still carries the host settings next to the plugin tables.
#[test]
fn host_settings_and_plugin_tables_share_the_plugins_table() {
    let config = parse(&format!(
        "[plugins]\nmax_restarts = 7\n[plugins.a]\nurl = \"https://example.com/a\"\nrev = \"{REV}\"\n"
    ));
    assert_eq!(config.plugins.max_restarts, 7);
    assert_eq!(config.plugins.entries.len(), 1);
    assert!(toml::from_str::<RuviConfig>("[plugins]\nmax_restart = 7\n").is_err());
}

#[test]
fn the_old_form_still_works_and_warns() {
    let config = parse(&format!(
        "[[plugin]]\nname = \"old\"\nurl = \"https://example.com/o\"\nrev = \"{REV}\"\n"
    ));
    assert_eq!(config_problems(&config), Vec::<String>::new());
    assert_eq!(plugin_specs(&config)[0].name, "old");
    let warning = deprecated_form_warning(&config).expect("warns");
    assert!(warning.contains("[plugins.old]"), "{warning}");
}

#[test]
fn bad_names_and_repeats_are_reported() {
    let config = parse(&format!(
        r#"
[plugins.a]
name = "b"
url = "https://example.com/a"
rev = "{REV}"

[plugins."bad name"]
url = "https://example.com/a"
rev = "{REV}"

[[plugin]]
name = "c"
url = "https://example.com/c"
rev = "{REV}"

[plugins.c]
url = "https://example.com/c"
rev = "{REV}"
"#
    ));
    let problems = config_problems(&config);
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains("[plugins.a]") && p.contains("section header"))
    );
    assert!(problems.iter().any(|p| p.contains("bad name")));
    assert!(problems.iter().any(|p| p.contains("twice")));
    let names: Vec<_> = plugin_specs(&config).into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["c"]);
}

/// Startup gates the external plugin host on this: keyed tables alone must
/// count, or `[plugins.<name>]` plugins never load.
#[test]
fn either_form_declares_plugins() {
    let entry = format!("url = \"https://example.com/h\"\nrev = \"{REV}\"\n");
    assert!(declares_plugins(&parse(&format!(
        "[plugins.harness]\n{entry}"
    ))));
    assert!(declares_plugins(&parse(&format!(
        "[[plugin]]\nname = \"old\"\n{entry}"
    ))));
    assert!(!declares_plugins(&parse("[plugins]\nmax_restarts = 7\n")));
}

/// An installed plugin declared as `[plugins.<name>]` is listed once, not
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
        "[plugins.harness]\nurl = \"https://example.com/h\"\nrev = \"{REV}\"\n"
    ));

    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_plugins(&PluginCommand::List, &paths, &config, &mut out, &mut err);

    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    assert_eq!(out.matches("harness").count(), 1, "{out}");
    assert!(out.contains("installed"), "{out}");
    assert!(!out.contains("not in config.toml"), "{out}");
}
